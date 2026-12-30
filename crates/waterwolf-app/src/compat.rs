//! Scripts injected into every WebView2 page at document start: volume
//! control, open-new-in-current-tab handling, in-page find and the Web
//! Animations shim (a no-op in Chromium, kept for parity).

const WEB_ANIMATIONS_SHIM: &str = r#"(function () {
  if (typeof window === 'undefined' || !window.Animation) return;
  var P = window.Animation.prototype;
  function state(anim) {
    if (!anim.__wwState) anim.__wwState = 'running';
    return anim.__wwState;
  }
  var methods = {
    play: function () { this.__wwState = 'running'; return this; },
    pause: function () { this.__wwState = 'paused'; return this; },
    cancel: function () { this.__wwState = 'idle'; },
    finish: function () { this.__wwState = 'finished'; },
    reverse: function () { this.__wwState = 'running'; return this; },
    persist: function () {},
    commitStyles: function () {},
    updatePlaybackRate: function () { return this; }
  };
  for (var name in methods) {
    if (typeof P[name] !== 'function') {
      try {
        Object.defineProperty(P, name, { value: methods[name], writable: true, configurable: true });
      } catch (e) {}
    }
  }
  function prop(name, get, set) {
    if (name in P) return;
    try {
      Object.defineProperty(P, name, { get: get, set: set || function (v) {}, configurable: true });
    } catch (e) {}
  }
  prop('playState', function () { return state(this); });
  prop('currentTime', function () { return null; });
  prop('startTime', function () { return null; });
  prop('playbackRate', function () { return 1; });
  prop('pending', function () { return false; });
  prop('id', function () { return this.__wwId || ''; }, function (v) { this.__wwId = v; });
  prop('onfinish', function () { return this.__wwOnFinish || null; }, function (v) { this.__wwOnFinish = v; });
  prop('oncancel', function () { return this.__wwOnCancel || null; }, function (v) { this.__wwOnCancel = v; });
  prop('ready', function () {
    if (!this.__wwReady) this.__wwReady = Promise.resolve(this);
    return this.__wwReady;
  });
  prop('finished', function () {
    if (!this.__wwFinished) this.__wwFinished = Promise.resolve(this);
    return this.__wwFinished;
  });
  if (window.Element && typeof Element.prototype.getAnimations !== 'function') {
    Element.prototype.getAnimations = function () { return []; };
  }
  if (window.Document && typeof Document.prototype.getAnimations !== 'function') {
    Document.prototype.getAnimations = function () { return []; };
  }
})();"#;

/// In-page find: `__wwFind(query, dir)` highlights the current match with a
/// DOM selection and an overlay box, scrolls the page (and any scrollable
/// containers) so the match is centered, and returns `"index/total"` (or
/// `"0/0"`). `__wwClearFind()` clears the selection and the overlay.
const FIND_SCRIPT: &str = r#"(function () {
  var state = { query: '', matches: [], index: 0, range: null, metric: null };
  var overlay = null;
  function parentOf(node) {
    if (!node) return null;
    if (node.parentElement) return node.parentElement;
    var p = node.parentNode;
    if (p && p.host) return p.host;
    return null;
  }
  function cloneRect(r) {
    return { left: r.left, top: r.top, width: r.width, height: r.height };
  }
  function validRect(r) {
    return !!r && (r.width > 0 || r.height > 0);
  }
  function rawRangeRect(range) {
    if (!range) return null;
    try {
      var r = range.getBoundingClientRect();
      return validRect(r) ? cloneRect(r) : null;
    } catch (e) {
      return null;
    }
  }
  function measureMarker(match) {
    var node = match.node;
    var parent = node.parentNode;
    if (!parent || typeof parent.insertBefore !== 'function') return null;
    if (parent.namespaceURI && parent.namespaceURI !== 'http://www.w3.org/1999/xhtml') return null;
    var text = node.nodeValue || '';
    if (match.start < 0 || match.end > text.length || match.start >= match.end) return null;
    var span = document.createElement('span');
    span.style.cssText =
      'display:inline !important;margin:0 !important;padding:0 !important;' +
      'border:0 !important;background:none !important;float:none !important;' +
      'position:static !important;width:auto !important;height:auto !important;';
    var mid = null, after = null;
    try {
      after = node.splitText(match.end);
      mid = node.splitText(match.start);
      parent.insertBefore(span, mid);
      span.appendChild(mid);
      var r = span.getBoundingClientRect();
      return validRect(r) ? cloneRect(r) : null;
    } catch (e) {
      return null;
    } finally {
      try {
        if (mid && span.parentNode) span.parentNode.insertBefore(mid, span);
        if (span.parentNode) span.parentNode.removeChild(span);
        node.nodeValue = text;
        if (mid && mid.parentNode) mid.parentNode.removeChild(mid);
        if (after && after.parentNode) after.parentNode.removeChild(after);
      } catch (e) {}
    }
  }
  function scrollSnapshot(match) {
    var list = [];
    var el = parentOf(match.node);
    var guard = 0;
    while (el && el !== document.documentElement && el !== document.body && guard++ < 40) {
      try {
        var style = window.getComputedStyle(el);
        var oy = style.overflowY;
        var ox = style.overflowX;
        var isY = oy === 'auto' || oy === 'scroll' || oy === 'overlay';
        var isX = ox === 'auto' || ox === 'scroll' || ox === 'overlay';
        if (isY || isX) list.push({ el: el, top: el.scrollTop, left: el.scrollLeft });
      } catch (e) {}
      el = parentOf(el);
    }
    return list;
  }
  function measureMatch(match) {
    state.metric = null;
    if (!match) return;
    var marker = measureMarker(match);
    if (!marker) return;
    var fixed = false;
    var el = parentOf(match.node);
    var guard = 0;
    while (el && guard++ < 40) {
      try {
        if (window.getComputedStyle(el).position === 'fixed') {
          fixed = true;
          break;
        }
      } catch (e) {}
      el = parentOf(el);
    }
    state.metric = {
      rect: marker,
      scrolls: scrollSnapshot(match),
      wx: fixed ? 0 : (window.scrollX || 0),
      wy: fixed ? 0 : (window.scrollY || 0),
      fixed: fixed
    };
  }
  function currentRect() {
    if (!state.range) return null;
    var m = state.metric;
    if (!m) return rawRangeRect(state.range);
    var rect = {
      left: m.rect.left,
      top: m.rect.top,
      width: m.rect.width,
      height: m.rect.height
    };
    if (!m.fixed) {
      rect.top -= ((window.scrollY || 0) - m.wy);
      rect.left -= ((window.scrollX || 0) - m.wx);
    }
    var scrolls = m.scrolls || [];
    for (var i = 0; i < scrolls.length; i++) {
      var s = scrolls[i];
      try {
        rect.top -= (s.el.scrollTop - s.top);
        rect.left -= (s.el.scrollLeft - s.left);
      } catch (e) {}
    }
    return rect;
  }
  function ensureOverlay() {
    if (overlay && overlay.parentNode) return overlay;
    overlay = document.getElementById('__ww-find-highlight');
    if (!overlay) {
      overlay = document.createElement('div');
      overlay.id = '__ww-find-highlight';
      overlay.style.cssText =
        'position:fixed;left:0;top:0;width:0;height:0;display:none;' +
        'pointer-events:none;z-index:2147483647;box-sizing:border-box;' +
        'background:rgba(255,196,0,0.35);' +
        'box-shadow:0 0 0 1.5px rgba(255,170,0,0.95);border-radius:2px;';
      (document.documentElement || document.body).appendChild(overlay);
    }
    return overlay;
  }
  function hideOverlay() {
    if (overlay) overlay.style.display = 'none';
  }
  function updateOverlay() {
    if (!state.range) {
      hideOverlay();
      return;
    }
    try {
      var rect = currentRect();
      if (!rect || (rect.width <= 0 && rect.height <= 0)) {
        hideOverlay();
        return;
      }
      var box = ensureOverlay();
      box.style.display = 'block';
      box.style.left = Math.max(0, rect.left) + 'px';
      box.style.top = Math.max(0, rect.top) + 'px';
      box.style.width = Math.max(1, rect.width) + 'px';
      box.style.height = Math.max(1, rect.height) + 'px';
    } catch (e) {
      hideOverlay();
    }
  }
  function collectFrom(root, out) {
    if (!root) return;
    var walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT, {
      acceptNode: function (node) {
        if (node.nodeType === 3) {
          var parent = node.parentElement;
          if (!parent) return NodeFilter.FILTER_REJECT;
          var tag = parent.tagName;
          if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEXTAREA') {
            return NodeFilter.FILTER_REJECT;
          }
          if (!node.nodeValue) return NodeFilter.FILTER_REJECT;
          try {
            var rects = parent.getClientRects ? parent.getClientRects() : null;
            if (rects && rects.length === 0) {
              var disp = window.getComputedStyle(parent).display;
              if (disp !== 'contents') return NodeFilter.FILTER_REJECT;
            }
          } catch (e) {}
          return NodeFilter.FILTER_ACCEPT;
        }
        if (node.nodeType === 1) {
          if (node.shadowRoot) collectFrom(node.shadowRoot, out);
          return NodeFilter.FILTER_SKIP;
        }
        return NodeFilter.FILTER_SKIP;
      }
    });
    var node;
    while ((node = walker.nextNode())) {
      if (node.nodeType === 3) out.push(node);
    }
  }
  function collect() {
    var root = document.body || document.documentElement;
    if (!root) return [];
    var nodes = [];
    collectFrom(root, nodes);
    return nodes;
  }
  function build(query) {
    state.query = query;
    state.matches = [];
    state.index = 0;
    state.range = null;
    state.metric = null;
    var needle = query.toLowerCase();
    if (!needle) return;
    var nodes = collect();
    for (var i = 0; i < nodes.length; i++) {
      var text = nodes[i].nodeValue;
      var lower = text.toLowerCase();
      if (lower.length !== text.length) continue;
      var pos = lower.indexOf(needle);
      while (pos !== -1) {
        state.matches.push({ node: nodes[i], start: pos, end: pos + needle.length });
        pos = lower.indexOf(needle, pos + needle.length);
      }
    }
  }
  function scrollToCurrent() {
    var match = state.matches[state.index];
    if (!match) return;
    var node = parentOf(match.node);
    var guard = 0;
    while (node && node !== document.documentElement && node !== document.body && guard++ < 40) {
      try {
        var style = window.getComputedStyle(node);
        var oy = style.overflowY;
        var ox = style.overflowX;
        var canY = (oy === 'auto' || oy === 'scroll' || oy === 'overlay') &&
          node.scrollHeight > node.clientHeight + 1;
        var canX = (ox === 'auto' || ox === 'scroll' || ox === 'overlay') &&
          node.scrollWidth > node.clientWidth + 1;
        if (canY || canX) {
          var r = currentRect();
          if (!r) break;
          var box = node.getBoundingClientRect();
          if (canY) {
            var dyBox = (r.top + r.height / 2) - (box.top + node.clientHeight / 2);
            if (Math.abs(dyBox) > 1) node.scrollTop += dyBox;
          }
          if (canX) {
            var dxBox = (r.left + r.width / 2) - (box.left + node.clientWidth / 2);
            if (Math.abs(dxBox) > 1) node.scrollLeft += dxBox;
          }
        }
      } catch (e) {}
      node = parentOf(node);
    }
    var r = currentRect();
    if (r) {
      var dy = (r.top + r.height / 2) - window.innerHeight / 2;
      if (Math.abs(dy) > 1) window.scrollBy(0, dy);
      var dx = (r.left + r.width / 2) - window.innerWidth / 2;
      if (Math.abs(dx) > 1 && document.documentElement.scrollWidth > window.innerWidth) {
        window.scrollBy(dx, 0);
      }
    }
    updateOverlay();
    window.requestAnimationFrame(updateOverlay);
    window.setTimeout(updateOverlay, 60);
  }
  function highlight(scroll) {
    var match = state.matches[state.index];
    if (!match) return;
    measureMatch(match);
    try {
      var range = document.createRange();
      range.setStart(match.node, match.start);
      range.setEnd(match.node, match.end);
      state.range = range;
      var selection = window.getSelection();
      if (selection) {
        selection.removeAllRanges();
        selection.addRange(range);
      }
    } catch (e) {
      state.range = null;
    }
    if (scroll) scrollToCurrent();
    else updateOverlay();
  }
  function onViewportChange() {
    if (state.range) updateOverlay();
  }
  window.addEventListener('scroll', onViewportChange, true);
  document.addEventListener('scroll', onViewportChange, true);
  window.addEventListener('resize', onViewportChange);
  window.__wwFind = function (query, dir) {
    query = String(query === undefined || query === null ? '' : query);
    if (!query) {
      window.__wwClearFind();
      return '0/0';
    }
    var fresh = query !== state.query;
    if (fresh) build(query);
    var total = state.matches.length;
    if (!total) return '0/0';
    if (fresh) {
      state.index = dir < 0 ? total - 1 : 0;
    } else if (dir !== 0) {
      state.index = (state.index + (dir > 0 ? 1 : -1) + total) % total;
    }
    highlight(fresh || dir !== 0);
    return (state.index + 1) + '/' + total;
  };
  window.__wwClearFind = function () {
    state.query = '';
    state.matches = [];
    state.index = 0;
    state.range = null;
    state.metric = null;
    hideOverlay();
    try {
      var selection = window.getSelection();
      if (selection) selection.removeAllRanges();
    } catch (e) {}
    return '';
  };
})();"#;

/// Browser-wide media volume: `__wwSetVolume(0..1)` sets the volume of all
/// `<video>`/`<audio>` elements, including ones created later. The value is
/// applied again on every `play` / `loadedmetadata` event.
const VOLUME_SCRIPT: &str = r#"(function () {
  if (window.__wwVolumeInit) return;
  window.__wwVolumeInit = true;
  if (typeof window.__wwVolume !== 'number') window.__wwVolume = 1;
  var siteControlled = new WeakSet();
  var appliedVolume = new WeakMap();
  var applying = false;
  function apply(el, unmute) {
    if (!el || (el.tagName !== 'VIDEO' && el.tagName !== 'AUDIO')) return;
    if (siteControlled.has(el)) return;
    var v = Number(window.__wwVolume);
    if (!(v >= 0)) v = 0;
    if (v > 1) v = 1;
    applying = true;
    try {
      el.volume = v;
      appliedVolume.set(el, v);
      if (unmute) el.muted = v <= 0;
    } catch (e) {}
    applying = false;
  }
  function applyTree(root, unmute, force) {
    if (!root) return;
    try {
      var list = root.querySelectorAll ? root.querySelectorAll('video,audio') : [];
      for (var i = 0; i < list.length; i++) {
        if (force) siteControlled.delete(list[i]);
        apply(list[i], unmute);
      }
    } catch (e) {}
  }
  window.__wwSetVolume = function (v) {
    v = Number(v);
    if (!(v >= 0)) v = 0;
    if (v > 1) v = 1;
    var changed = Math.abs(Number(window.__wwVolume) - v) > 0.001;
    window.__wwVolume = v;
    if (!changed && window.__wwVolumeApplied) return v;
    window.__wwVolumeApplied = true;
    applyTree(document, true, true);
    return v;
  };
  document.addEventListener('volumechange', function (e) {
    var el = e.target;
    if (!el || (el.tagName !== 'VIDEO' && el.tagName !== 'AUDIO')) return;
    if (applying) return;
    var last = appliedVolume.get(el);
    if (typeof last === 'number' && Math.abs(Number(el.volume) - last) < 0.001) return;
    siteControlled.add(el);
  }, true);
  document.addEventListener('play', function (e) { apply(e.target, false); }, true);
  document.addEventListener('playing', function (e) { apply(e.target, false); }, true);
  document.addEventListener('loadedmetadata', function (e) { apply(e.target, false); }, true);
  document.addEventListener('loadstart', function (e) { apply(e.target, false); }, true);
  if (window.HTMLMediaElement && HTMLMediaElement.prototype.play) {
    var origPlay = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
      apply(this, false);
      return origPlay.apply(this, arguments);
    };
  }
})();"#;

/// Open links that ask for a new tab (`target=_blank`, `window.open`) in the
/// current tab unless the user holds a modifier or opens them from the
/// context menu. Toggled by `window.__wwOpenNewInCurrent`.
const OPEN_NEW_IN_CURRENT_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  if (typeof window.__wwOpenNewInCurrent !== 'boolean') window.__wwOpenNewInCurrent = true;
  function resolve(url) {
    try {
      var u = new URL(String(url), window.location.href);
      return (u.protocol === 'http:' || u.protocol === 'https:') ? u.href : null;
    } catch (e) {
      return null;
    }
  }
  document.addEventListener('click', function (e) {
    if (!window.__wwOpenNewInCurrent) return;
    if (e.defaultPrevented || e.button !== 0 || e.ctrlKey || e.metaKey || e.shiftKey || e.altKey) return;
    var el = e.target;
    while (el && el !== document && !(el.tagName === 'A' && el.href)) el = el.parentElement;
    if (!el || el.tagName !== 'A' || !el.href) return;
    if (el.hasAttribute && el.hasAttribute('download')) return;
    var target = (el.getAttribute('target') || '').toLowerCase();
    if (target !== '_blank' && target !== '_new') return;
    var href = resolve(el.href);
    if (!href) return;
    e.preventDefault();
    e.stopPropagation();
    window.location.href = href;
  }, true);
  var origOpen = window.open;
  window.open = function (url) {
    if (window.__wwOpenNewInCurrent && typeof url === 'string') {
      var text = url.trim();
      if (text && text.toLowerCase() !== 'about:blank') {
        var href = resolve(text);
        if (href) {
          window.location.href = href;
          return window;
        }
      }
    }
    return origOpen ? origOpen.apply(window, arguments) : null;
  };
})();"#;

/// Frame-rate diagnostics enabled with `WATERWOLF_FPS_LOG=1` (printed by
/// `WATERWOLF_DEBUG_JS=1` as `ww-fps fps=… videos=… playing=…`).
const FPS_LOG_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  var frames = 0;
  var last = performance.now();
  function tick(t) {
    frames++;
    var dt = t - last;
    if (dt >= 1000) {
      var videos = document.querySelectorAll('video');
      var playing = 0;
      var muted = 0;
      for (var i = 0; i < videos.length; i++) {
        var v = videos[i];
        if (!v.paused && v.readyState >= 2) playing++;
        if (v.muted) muted++;
      }
      var vinfo = '';
      if (videos.length) {
        vinfo = ' v0vol=' + Number(videos[0].volume).toFixed(2) +
          ' v0muted=' + videos[0].muted + ' v0paused=' + videos[0].paused;
      }
      console.log('ww-fps fps=' + Math.round(frames * 1000 / dt) +
        ' videos=' + videos.length + ' playing=' + playing +
        ' muted=' + muted + vinfo + ' host=' + location.host);
      frames = 0;
      last = t;
    }
    requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
})();"#;


/// Console bridge used by tests: forwards page console output to the host
/// (which prints it when `WATERWOLF_DEBUG_JS` is set).
const DEBUG_JS_SCRIPT: &str = r#"(function () {
  function send(level, args) {
    try {
      if (!window.chrome || !window.chrome.webview || !window.chrome.webview.postMessage) return;
      var parts = [];
      for (var i = 0; i < args.length; i++) {
        var a = args[i];
        if (typeof a === 'string') { parts.push(a); continue; }
        try { parts.push(JSON.stringify(a)); } catch (e) { parts.push(String(a)); }
      }
      window.chrome.webview.postMessage('wwlog [' + level + '] ' + parts.join(' '));
    } catch (e) {}
  }
  var levels = ['log', 'info', 'warn', 'error', 'debug'];
  for (var i = 0; i < levels.length; i++) {
    (function (level) {
      var orig = console[level];
      console[level] = function () {
        send(level, arguments);
        if (orig) return orig.apply(console, arguments);
      };
    })(levels[i]);
  }
  window.addEventListener('error', function (e) {
    send('error', ['JS error: ' + e.message + ' @ ' + e.filename + ':' + e.lineno]);
  });
  window.addEventListener('unhandledrejection', function (e) {
    send('error', ['unhandledrejection: ' + (e.reason && e.reason.message ? e.reason.message : String(e.reason))]);
  });
})();"#;

/// Wrap an initialization script snippet so an error in one helper never
/// prevents the remaining helpers from running.
fn push_wrapped(script: &mut String, source: &str) {
    script.push_str("try {\n");
    script.push_str(source);
    script.push_str(
        "\n} catch (e) { try { console.error('waterwolf init script error: ' + (e && e.message ? e.message : e)); } catch (_) {} }\n",
    );
}

/// Core initialization script installed by wry on every document: volume,
/// open-new-in-current, find, FPS diagnostics and the animation shim.
pub fn document_start_script(settings: &crate::settings::Settings) -> String {
    let volume = if settings.volume.is_finite() {
        settings.volume.clamp(0.0, 1.0)
    } else {
        1.0
    };
    let mut script = String::new();
    script.push_str("window.__wwVolume = ");
    script.push_str(&format!("{volume:.3}"));
    script.push_str(";\nwindow.__wwOpenNewInCurrent = ");
    script.push_str(if settings.open_new_in_current { "true" } else { "false" });
    script.push_str(";\n");
    if std::env::var_os("WATERWOLF_DEBUG_JS").is_some() {
        push_wrapped(&mut script, DEBUG_JS_SCRIPT);
    }
    push_wrapped(&mut script, WEB_ANIMATIONS_SHIM);
    push_wrapped(&mut script, FIND_SCRIPT);
    push_wrapped(&mut script, VOLUME_SCRIPT);
    push_wrapped(&mut script, OPEN_NEW_IN_CURRENT_SCRIPT);
    push_wrapped(&mut script, PIP_HELPER_SCRIPT);
    if std::env::var_os("WATERWOLF_FPS_LOG").is_some() {
        push_wrapped(&mut script, FPS_LOG_SCRIPT);
    }
    script
}

fn site_exceptions_script(settings: &crate::settings::Settings) -> String {
    let mut map = serde_json::Map::new();
    for item in &settings.site_exceptions {
        map.insert(
            item.host.clone(),
            serde_json::json!({
                "https_only": item.https_only,
                "fingerprint": item.fingerprint,
                "cookie_banner": item.cookie_banner,
                "autoplay": item.autoplay,
                "adblock_cosmetic": item.adblock_cosmetic,
                "safe_browsing": item.safe_browsing,
            }),
        );
    }
    let data = serde_json::to_string(&map).unwrap_or_else(|_| "{}".to_owned());
    format!(
        "window.__wwSiteExceptions = {data};\nwindow.__wwSiteExempt = function(flag){{try{{var h=(location.hostname||'').toLowerCase().replace(/^www\\./,'');var list=window.__wwSiteExceptions||{{}};var cur=h;while(cur){{if(list[cur]&&list[cur][flag])return true;var i=cur.indexOf('.');if(i<0)break;cur=cur.slice(i+1);}}return false;}}catch(e){{return false;}}}};\n"
    )
}

const AUTOPLAY_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  if (window.__wwAutoplaySet) { window.__wwAutoplaySet(true); return; }
  var enabled = true;
  var pending = [];
  window.__wwAutoplaySet = function (value) { enabled = value; if (!value) { pending = []; } };
  function allowed() {
    if (!enabled) return true;
    if (window.__wwSiteExempt && window.__wwSiteExempt('autoplay')) return true;
    try { if (navigator.userActivation && navigator.userActivation.hasBeenActive) return true; } catch (e) {}
    return false;
  }
  document.addEventListener('play', function (e) {
    var el = e.target;
    if (!el || (el.tagName !== 'VIDEO' && el.tagName !== 'AUDIO')) return;
    if (allowed()) return;
    try { el.pause(); } catch (err) {}
    if (pending.indexOf(el) < 0) pending.push(el);
  }, true);
  function unlock() {
    if (!pending.length) return;
    var list = pending.slice();
    pending = [];
    for (var i = 0; i < list.length; i++) {
      try { if (list[i].isConnected) list[i].play().catch(function () {}); } catch (e) {}
    }
  }
  document.addEventListener('pointerdown', unlock, true);
  document.addEventListener('keydown', unlock, true);
  document.addEventListener('touchstart', unlock, true);
})();"#;

const MOUSE_GESTURES_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  if (window.__wwGesturesSet) { window.__wwGesturesSet(true); return; }
  var enabled = true;
  window.__wwGesturesSet = function (value) { enabled = value; };
  var start = null;
  var moved = false;
  var trail = null;
  function send(action) {
    try {
      if (window.chrome && window.chrome.webview && window.chrome.webview.postMessage) {
        window.chrome.webview.postMessage(JSON.stringify({ ww: 'gesture', action: action }));
      }
    } catch (e) {}
  }
  document.addEventListener('mousedown', function (e) {
    if (!enabled || e.button !== 2) return;
    start = { x: e.clientX, y: e.clientY };
    moved = false;
  }, true);
  document.addEventListener('mousemove', function (e) {
    if (!start) return;
    var dx = e.clientX - start.x;
    var dy = e.clientY - start.y;
    if (Math.abs(dx) > 18 || Math.abs(dy) > 18) moved = true;
    if (moved) {
      if (!trail) {
        trail = document.createElement('div');
        trail.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;width:10px;height:10px;border-radius:50%;background:rgba(77,163,255,.85);box-shadow:0 0 8px rgba(0,0,0,.5);display:none;';
        (document.documentElement || document.body).appendChild(trail);
      }
      trail.style.display = 'block';
      trail.style.left = (e.clientX - 5) + 'px';
      trail.style.top = (e.clientY - 5) + 'px';
    }
  }, true);
  document.addEventListener('mouseup', function (e) {
    if (!start) return;
    var dx = e.clientX - start.x;
    var dy = e.clientY - start.y;
    var wasMoved = moved;
    start = null;
    moved = false;
    if (trail) trail.style.display = 'none';
    if (!wasMoved) return;
    var action = '';
    if (Math.abs(dx) > Math.abs(dy)) {
      action = dx < 0 ? 'back' : 'forward';
    } else {
      action = dy < 0 ? 'new-tab' : 'reload';
    }
    if (action) {
      try { e.preventDefault(); e.stopPropagation(); } catch (err) {}
      send(action);
    }
  }, true);
  document.addEventListener('contextmenu', function (e) {
    if (enabled && moved) { e.preventDefault(); e.stopPropagation(); }
  }, true);
})();"#;

const PIP_HELPER_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  if (window.__wwPipPick) return;
  var picker = null;
  function closePicker() {
    if (picker && picker.parentNode) picker.parentNode.removeChild(picker);
    picker = null;
  }
  function request(video) {
    try {
      if (document.pictureInPictureElement === video) { document.exitPictureInPicture().catch(function () {}); return; }
      if (typeof video.requestPictureInPicture === 'function') {
        video.requestPictureInPicture().catch(function (e) {
          console.warn('waterwolf PiP failed: ' + (e && e.message ? e.message : e));
        });
      }
    } catch (e) {}
  }
  window.__wwPipPick = function () {
    if (document.pictureInPictureElement) { document.exitPictureInPicture().catch(function () {}); return; }
    var videos = Array.prototype.slice.call(document.querySelectorAll('video')).filter(function (v) {
      return v.readyState > 0 && (v.videoWidth > 0 || v.currentSrc || v.src);
    });
    if (!videos.length) { console.warn('waterwolf PiP: no video on page'); return; }
    if (videos.length === 1) { request(videos[0]); return; }
    closePicker();
    picker = document.createElement('div');
    picker.id = '__ww_pip_picker';
    picker.style.cssText = 'position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,.55);display:flex;align-items:center;justify-content:center;font:14px system-ui,sans-serif;';
    var panel = document.createElement('div');
    panel.style.cssText = 'background:#1b1f27;color:#e8eaed;border-radius:10px;padding:14px;min-width:280px;max-width:80vw;max-height:80vh;overflow:auto;box-shadow:0 10px 40px rgba(0,0,0,.5);';
    var title = document.createElement('div');
    title.textContent = 'Выберите видео для картинки в картинке';
    title.style.cssText = 'font-weight:600;margin-bottom:10px;';
    panel.appendChild(title);
    videos.forEach(function (v, index) {
      var btn = document.createElement('button');
      btn.textContent = 'Видео ' + (index + 1) + (v.title ? ' — ' + v.title : '') + (v.duration ? ' (' + Math.round(v.duration) + ' с)' : '');
      btn.style.cssText = 'display:block;width:100%;text-align:left;margin:4px 0;padding:9px 10px;border:1px solid #3a4250;border-radius:6px;background:#252b35;color:#e8eaed;cursor:pointer;';
      btn.addEventListener('click', function (e) { e.stopPropagation(); closePicker(); request(v); });
      panel.appendChild(btn);
    });
    var cancel = document.createElement('button');
    cancel.textContent = 'Отмена';
    cancel.style.cssText = 'margin-top:8px;padding:7px 12px;border:1px solid #3a4250;border-radius:6px;background:transparent;color:#aab2bf;cursor:pointer;';
    cancel.addEventListener('click', function (e) { e.stopPropagation(); closePicker(); });
    panel.appendChild(cancel);
    picker.addEventListener('click', function (e) { if (e.target === picker) closePicker(); });
    picker.appendChild(panel);
    (document.documentElement || document.body).appendChild(picker);
  };
  document.addEventListener('mouseover', function (e) {
    var v = e.target;
    if (!v || v.tagName !== 'VIDEO' || typeof v.requestPictureInPicture !== 'function') return;
    var btn = document.getElementById('__ww_pip_hover_btn');
    if (!btn) {
      btn = document.createElement('button');
      btn.id = '__ww_pip_hover_btn';
      btn.textContent = 'PiP';
      btn.title = 'Картинка в картинке';
      btn.style.cssText = 'position:fixed;z-index:2147483646;padding:4px 8px;border:0;border-radius:4px;background:rgba(20,24,32,.82);color:#fff;font:12px system-ui,sans-serif;cursor:pointer;display:none;';
      btn.addEventListener('click', function (ev) { ev.preventDefault(); ev.stopPropagation(); request(v); btn.style.display = 'none'; });
      btn.addEventListener('mouseleave', function () { btn.style.display = 'none'; });
      (document.documentElement || document.body).appendChild(btn);
    }
    try {
      var r = v.getBoundingClientRect();
      btn.style.left = Math.max(4, r.left + 8) + 'px';
      btn.style.top = Math.max(4, r.top + 8) + 'px';
      btn.style.display = 'block';
      v.addEventListener('mouseleave', function () { btn.style.display = 'none'; }, { once: true });
    } catch (err) {}
  }, true);
})();"#;

/// Interactive element picker used by the adblock zapper. Clicking an element
/// posts its CSS selector back to the host; Escape cancels.
pub fn element_picker_script() -> &'static str {
    r#"(function () {
  if (window.top !== window) return;
  if (window.__wwPickerActive) return;
  window.__wwPickerActive = true;
  var box = document.createElement('div');
  box.style.cssText = 'position:fixed;z-index:2147483647;pointer-events:none;border:2px solid #ff5a5f;background:rgba(255,90,95,.16);display:none;box-sizing:border-box;';
  (document.documentElement || document.body).appendChild(box);
  var current = null;
  function selectorFor(el) {
    if (!el || el.nodeType !== 1) return '';
    if (el.id) return '#' + CSS.escape(el.id);
    var parts = [];
    var node = el;
    var depth = 0;
    while (node && node.nodeType === 1 && node !== document.documentElement && depth < 8) {
      var part = node.tagName.toLowerCase();
      if (node.id) { part = '#' + CSS.escape(node.id); parts.unshift(part); break; }
      var cls = (typeof node.className === 'string' ? node.className : '').trim().split(/\s+/).filter(Boolean).slice(0, 3);
      if (cls.length) part += '.' + cls.map(function (c) { return CSS.escape(c); }).join('.');
      var parent = node.parentElement;
      if (parent) {
        var same = Array.prototype.filter.call(parent.children, function (c) { return c.tagName === node.tagName; });
        if (same.length > 1) part += ':nth-of-type(' + (same.indexOf(node) + 1) + ')';
      }
      parts.unshift(part);
      node = node.parentElement;
      depth++;
    }
    return parts.join(' > ');
  }
  function cleanup() {
    document.removeEventListener('mousemove', onMove, true);
    document.removeEventListener('click', onClick, true);
    document.removeEventListener('keydown', onKey, true);
    window.__wwPickerActive = false;
    if (box.parentNode) box.parentNode.removeChild(box);
  }
  function send(selector, cancel) {
    try {
      if (window.chrome && window.chrome.webview && window.chrome.webview.postMessage) {
        window.chrome.webview.postMessage(JSON.stringify({ ww: 'zapper', selector: selector || '', cancel: !!cancel, host: location.hostname }));
      }
    } catch (e) {}
  }
  function onMove(e) {
    var el = e.target;
    if (!el || el.nodeType !== 1) return;
    current = el;
    var r = el.getBoundingClientRect();
    box.style.display = 'block';
    box.style.left = r.left + 'px';
    box.style.top = r.top + 'px';
    box.style.width = r.width + 'px';
    box.style.height = r.height + 'px';
  }
  function onClick(e) {
    e.preventDefault();
    e.stopPropagation();
    var selector = selectorFor(current || e.target);
    cleanup();
    send(selector, false);
  }
  function onKey(e) {
    if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); cleanup(); send('', true); }
  }
  document.addEventListener('mousemove', onMove, true);
  document.addEventListener('click', onClick, true);
  document.addEventListener('keydown', onKey, true);
})();"#
}

/// Settings-dependent script registered through WebView2 document-start
/// injection, so changing theme-level page preferences, cosmetic rules,
/// userscripts or the password manager applies to future navigations without
/// recreating the WebView.
pub fn dynamic_script(settings: &crate::settings::Settings) -> String {
    let mut script = String::new();
    script.push_str(&site_exceptions_script(settings));
    script.push_str("window.__wwSpellcheck = ");
    script.push_str(if settings.spellcheck_enabled { "true" } else { "false" });
    script.push_str(";\nwindow.__wwSpellcheckLangs = ");
    script.push_str(&serde_json::to_string(&settings.spellcheck_languages).unwrap_or_else(|_| "\"\"".to_owned()));
    script.push_str(";\n");
    push_wrapped(&mut script, SPELLCHECK_SCRIPT);
    if settings.password_manager_enabled {
        push_wrapped(&mut script, LOGIN_CAPTURE_SCRIPT);
    }
    if settings.adblock_enabled && settings.adblock_cosmetic_enabled {
        let rules = crate::adblock::cosmetic_rules_json();
        let css_script = COSMETIC_SCRIPT.replace("__WW_COSMETIC_RULES__", &rules);
        push_wrapped(&mut script, &css_script);
    }
    let css = page_css(settings);
    if !css.is_empty() {
        let css_json = serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".to_owned());
        push_wrapped(&mut script, &style_script(&css_json));
    }
    if settings.cookie_banner_block {
        push_wrapped(&mut script, COOKIE_BANNER_SCRIPT);
    }
    if settings.fingerprint_protection {
        push_wrapped(&mut script, FINGERPRINT_SCRIPT);
    }
    if settings.autoplay_blocked {
        push_wrapped(&mut script, AUTOPLAY_SCRIPT);
    }
    if settings.mouse_gestures {
        push_wrapped(&mut script, MOUSE_GESTURES_SCRIPT);
    }
    push_wrapped(&mut script, DIRTY_SCRIPT);
    if settings.caret_browsing {
        push_wrapped(&mut script, CARET_SCRIPT);
    }
    if settings.user_scripts_enabled {
        let scripts = crate::userscripts::load_scripts();
        if !scripts.is_empty() {
            script.push_str(&crate::userscripts::injection_script(&scripts));
            script.push('\n');
        }
    }
    if let Some(styles) = crate::userscripts::userstyles_script() {
        push_wrapped(&mut script, &styles);
    }
    script
}

fn style_script(css_json: &str) -> String {
    format!(
        "(function(){{var css={css_json};function add(){{var root=document.head||document.body||document.documentElement;if(!root)return;var old=document.querySelectorAll('style[data-waterwolf-font]');for(var i=0;i<old.length;i++)old[i].remove();var el=document.createElement('style');el.setAttribute('data-waterwolf-font','');el.textContent=css;root.appendChild(el);}}if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',add);else add();}})();"
    )
}

/// Runtime part of `dynamic_script` applied to the already loaded document.
pub fn dynamic_runtime_script(settings: &crate::settings::Settings) -> String {
    let mut script = String::new();
    script.push_str(&site_exceptions_script(settings));
    script.push_str("window.__wwSpellcheck = ");
    script.push_str(if settings.spellcheck_enabled { "true" } else { "false" });
    script.push_str(";\nwindow.__wwSpellcheckLangs = ");
    script.push_str(&serde_json::to_string(&settings.spellcheck_languages).unwrap_or_else(|_| "\"\"".to_owned()));
    script.push_str(";\n");
    push_wrapped(&mut script, SPELLCHECK_SCRIPT);
    if settings.adblock_enabled && settings.adblock_cosmetic_enabled {
        let rules = crate::adblock::cosmetic_rules_json();
        let css_script = COSMETIC_SCRIPT.replace("__WW_COSMETIC_RULES__", &rules);
        push_wrapped(&mut script, &css_script);
    } else {
        script.push_str("(function(){var old=document.querySelectorAll('style[data-waterwolf-cosmetic]');for(var i=0;i<old.length;i++)old[i].remove();})();\n");
    }
    let css = page_css(settings);
    if !css.is_empty() {
        let css_json = serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".to_owned());
        push_wrapped(&mut script, &style_script(&css_json));
    } else {
        script.push_str("(function(){var old=document.querySelectorAll('style[data-waterwolf-font]');for(var i=0;i<old.length;i++)old[i].remove();})();\n");
    }
    if settings.cookie_banner_block {
        push_wrapped(&mut script, COOKIE_BANNER_SCRIPT);
    }
    if settings.fingerprint_protection {
        push_wrapped(&mut script, FINGERPRINT_SCRIPT);
    }
    if settings.autoplay_blocked {
        push_wrapped(&mut script, AUTOPLAY_SCRIPT);
    } else {
        script.push_str("if (window.__wwAutoplaySet) window.__wwAutoplaySet(false);\n");
    }
    if settings.mouse_gestures {
        push_wrapped(&mut script, MOUSE_GESTURES_SCRIPT);
    } else {
        script.push_str("if (window.__wwGesturesSet) window.__wwGesturesSet(false);\n");
    }
    push_wrapped(&mut script, DIRTY_SCRIPT);
    if settings.caret_browsing {
        push_wrapped(&mut script, CARET_SCRIPT);
    } else {
        script.push_str("if (window.__wwCaretSet) window.__wwCaretSet(false);\n");
    }
    script
}

fn page_css(settings: &crate::settings::Settings) -> String {
    let mut css = String::new();
    let family = settings.font_family.trim();
    if !family.is_empty() {
        let safe: String = family
            .chars()
            .filter(|ch| !matches!(ch, ';' | '{' | '}' | '<' | '>'))
            .collect();
        css.push_str(&format!(
            "html, body, body p, body div, body span, body a, body li, body td, body th, body input, body textarea, body button, body select {{ font-family: {safe} !important; }}"
        ));
    } else if !settings.page_font.is_empty() {
        css.push_str(&font_css(&settings.page_font));
    }
    if settings.min_font_size > 0 {
        css.push_str(&format!(
            "html, body, body p, body div, body span, body a, body li, body td, body th {{ font-size: max({}px, 1em); }}",
            settings.min_font_size
        ));
    }
    if settings.reduced_motion {
        css.push_str("*, *::before, *::after { animation-duration: 0.001ms !important; animation-iteration-count: 1 !important; transition-duration: 0.001ms !important; scroll-behavior: auto !important; }");
    }
    css
}

fn font_css(font: &str) -> String {
    let family = match font {
        "serif" => "Georgia, 'Times New Roman', serif",
        "mono" => "Consolas, 'Courier New', monospace",
        _ => "'Segoe UI', Arial, sans-serif",
    };
    format!(
        "html, body, body p, body div, body span, body a, body li, body td, body th, body input, body textarea, body button, body select {{ font-family: {family} !important; }}"
    )
}

const SPELLCHECK_SCRIPT: &str = r#"(function () {
  var enabled = window.__wwSpellcheck !== false;
  var langs = String(window.__wwSpellcheckLangs || '').split(',').map(function (s) { return s.trim(); }).filter(Boolean);
  function apply(el) {
    if (!el || !el.tagName) return;
    var tag = el.tagName;
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && !el.isContentEditable) return;
    if (tag === 'INPUT') {
      var type = (el.getAttribute('type') || 'text').toLowerCase();
      if (type === 'password' || type === 'email' || type === 'number' || type === 'checkbox' || type === 'radio') return;
    }
    try { el.spellcheck = enabled; } catch (e) {}
    if (enabled && langs.length && !el.getAttribute('data-ww-lang')) {
      try { el.setAttribute('data-ww-lang', '1'); el.setAttribute('lang', langs[0]); } catch (e) {}
    }
  }
  function applyAll() {
    var list = document.querySelectorAll('input, textarea, [contenteditable]');
    for (var i = 0; i < list.length; i++) apply(list[i]);
  }
  document.addEventListener('focusin', function (e) { apply(e.target); }, true);
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', applyAll);
  else applyAll();
})();"#;

const CARET_SCRIPT: &str = r#"(function () {
  if (window.__wwCaretSet) { window.__wwCaretSet(true); return; }
  var enabled = true;
  var caret = null;
  var overlay = null;
  var lastNode = null;
  var lastOffset = 0;
  function ensureOverlay() {
    if (overlay) return overlay;
    overlay = document.createElement('div');
    overlay.id = '__ww_caret_overlay';
    overlay.style.cssText = 'position:fixed;width:2px;height:18px;background:#4da3ff;pointer-events:none;z-index:2147483647;display:none;box-shadow:0 0 2px rgba(0,0,0,.6);';
    if (document.documentElement) document.documentElement.appendChild(overlay);
    return overlay;
  }
  function isEditable(el) {
    if (!el) return false;
    var tag = el.tagName;
    if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return true;
    return !!el.isContentEditable;
  }
  function textNodes() {
    var out = [];
    if (!document.body) return out;
    var walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, {
      acceptNode: function (node) {
        if (!node.nodeValue || !node.nodeValue.trim()) return NodeFilter.FILTER_REJECT;
        var parent = node.parentElement;
        if (!parent) return NodeFilter.FILTER_REJECT;
        var style = window.getComputedStyle(parent);
        if (style.display === 'none' || style.visibility === 'hidden' || style.opacity === '0') return NodeFilter.FILTER_REJECT;
        return NodeFilter.FILTER_ACCEPT;
      }
    });
    while (walker.nextNode()) out.push(walker.currentNode);
    return out;
  }
  function setCaret(node, offset) {
    if (!node) return;
    var len = (node.nodeValue || '').length;
    offset = Math.max(0, Math.min(len, offset));
    lastNode = node; lastOffset = offset;
    try {
      var range = document.createRange();
      range.setStart(node, offset);
      range.collapse(true);
      var sel = window.getSelection();
      if (sel) { sel.removeAllRanges(); sel.addRange(range); }
      caret = range;
    } catch (e) { return; }
    drawOverlay();
  }
  function drawOverlay() {
    if (!enabled) return;
    var ov = ensureOverlay();
    if (!caret) { ov.style.display = 'none'; return; }
    var rect = null;
    try {
      var r = caret.cloneRange();
      var node = caret.startContainer;
      var len = (node.nodeValue || '').length;
      if (node.nodeType === 3 && len > 0) {
        var start = Math.min(caret.startOffset, len - 1);
        r.setStart(node, start);
        r.setEnd(node, Math.min(start + 1, len));
        var rects = r.getClientRects();
        if (rects.length) rect = rects[0];
      }
      if (!rect) rect = caret.getBoundingClientRect();
    } catch (e) {}
    if (!rect || (rect.width === 0 && rect.height === 0)) {
      var rects2 = [];
      try { rects2 = caret.getClientRects(); } catch (e) {}
      if (rects2.length) rect = rects2[0];
    }
    if (!rect) { ov.style.display = 'none'; return; }
    ov.style.display = 'block';
    ov.style.left = Math.round(rect.left) + 'px';
    ov.style.top = Math.round(rect.top) + 'px';
    ov.style.height = Math.max(14, Math.round(rect.height)) + 'px';
  }
  function ensureCaret() {
    if (caret && caret.startContainer && caret.startContainer.isConnected) return;
    var nodes = textNodes();
    if (!nodes.length) return;
    if (lastNode && lastNode.isConnected) { setCaret(lastNode, lastOffset); return; }
    setCaret(nodes[0], 0);
  }
  function moveByChar(delta) {
    ensureCaret();
    if (!caret || caret.startContainer.nodeType !== 3) return;
    var node = caret.startContainer;
    var offset = caret.startOffset + delta;
    if (offset < 0 || offset > (node.nodeValue || '').length) {
      var nodes = textNodes();
      var idx = nodes.indexOf(node);
      if (idx >= 0) {
        if (delta < 0 && idx > 0) { var prev = nodes[idx - 1]; setCaret(prev, (prev.nodeValue || '').length); }
        else if (delta > 0 && idx + 1 < nodes.length) { setCaret(nodes[idx + 1], 0); }
      }
      return;
    }
    setCaret(node, offset);
  }
  function moveVertical(direction) {
    ensureCaret();
    if (!caret) return;
    var ov = ensureOverlay();
    var rect = ov.getBoundingClientRect();
    var x = rect.left + 1;
    var y = rect.top + (direction > 0 ? rect.height + 3 : -3);
    var range = document.caretRangeFromPoint ? document.caretRangeFromPoint(x, y) : null;
    if (range && range.startContainer) {
      if (range.startContainer.nodeType === 3) setCaret(range.startContainer, range.startOffset);
    } else if (document.caretPositionFromPoint) {
      var pos = document.caretPositionFromPoint(x, y);
      if (pos && pos.offsetNode) setCaret(pos.offsetNode, pos.offset);
    }
  }
  function onKeyDown(e) {
    if (!enabled || e.ctrlKey || e.altKey || e.metaKey) return;
    if (isEditable(e.target) || isEditable(document.activeElement)) return;
    var key = e.key;
    if (key === 'ArrowRight' || key === 'ArrowLeft') {
      e.preventDefault();
      moveByChar(key === 'ArrowRight' ? 1 : -1);
      var ov = ensureOverlay();
      if (ov.style.display !== 'none') ov.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    } else if (key === 'ArrowDown' || key === 'ArrowUp') {
      e.preventDefault();
      moveVertical(key === 'ArrowDown' ? 1 : -1);
    } else if (key === 'Home' || key === 'End') {
      if (!caret || caret.startContainer.nodeType !== 3) return;
      e.preventDefault();
      setCaret(caret.startContainer, key === 'Home' ? 0 : (caret.startContainer.nodeValue || '').length);
    }
  }
  function onClick(e) {
    if (!enabled) return;
    var range = document.caretRangeFromPoint ? document.caretRangeFromPoint(e.clientX, e.clientY) : null;
    if (range && range.startContainer && range.startContainer.nodeType === 3) {
      setTimeout(function () { setCaret(range.startContainer, range.startOffset); }, 0);
    }
  }
  function onScroll() { drawOverlay(); }
  window.__wwCaretSet = function (value) {
    enabled = !!value;
    if (enabled) {
      window.addEventListener('keydown', onKeyDown, true);
      document.addEventListener('click', onClick, true);
      window.addEventListener('scroll', onScroll, true);
      window.addEventListener('resize', onScroll, true);
      ensureOverlay();
    } else {
      window.removeEventListener('keydown', onKeyDown, true);
      document.removeEventListener('click', onClick, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('resize', onScroll, true);
      if (overlay) overlay.style.display = 'none';
      caret = null;
    }
  };
  window.__wwCaretSet(true);
})();"#;

const LOGIN_CAPTURE_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  if (window.__wwLoginCaptureInstalled) return;
  window.__wwLoginCaptureInstalled = true;
  function send(form) {
    try {
      if (!form || !form.querySelector) return;
      if (!window.chrome || !window.chrome.webview || !window.chrome.webview.postMessage) return;
      var pass = form.querySelector('input[type="password"]');
      if (!pass || !pass.value) return;
      var user = form.querySelector('input[type="email"], input[type="text"], input[type="tel"], input[name*="user" i], input[name*="login" i], input[name*="email" i], input[autocomplete*="username" i]');
      var msg = { ww: 'login', host: location.hostname, username: user ? user.value : '', password: pass.value };
      window.chrome.webview.postMessage(JSON.stringify(msg));
    } catch (e) {}
  }
  document.addEventListener('submit', function (e) { send(e.target); }, true);
})();"#;

const COSMETIC_SCRIPT: &str = r#"(function () {
  if (window.__wwSiteExempt && window.__wwSiteExempt('adblock_cosmetic')) return;
  var rules = __WW_COSMETIC_RULES__;
  if (!rules || !rules.length) return;
  var host = (location.hostname || '').toLowerCase().replace(/\.$/, '');
  var sels = [];
  for (var i = 0; i < rules.length; i++) {
    var rule = rules[i];
    var scope = rule.host;
    if (scope && host !== scope && host.slice(-(scope.length + 1)) !== '.' + scope) continue;
    if (rule.selector && sels.indexOf(rule.selector) < 0) sels.push(rule.selector);
  }
  if (!sels.length) return;
  var css = sels.join(',') + '{display:none !important;}';
  function add() {
    try {
      var old = document.querySelectorAll('style[data-waterwolf-cosmetic]');
      for (var j = 0; j < old.length; j++) old[j].remove();
      var el = document.createElement('style');
      el.setAttribute('data-waterwolf-cosmetic', '');
      el.textContent = css;
      (document.head || document.documentElement || document).appendChild(el);
    } catch (e) {}
  }
  if (document.documentElement) add();
  else document.addEventListener('DOMContentLoaded', add);
})();"#;



const DIRTY_SCRIPT: &str = r#"(function () {
  if (window.top !== window) return;
  if (window.__wwDirtyInstalled) return;
  window.__wwDirtyInstalled = true;
  window.__wwDirty = false;
  var last = 0;
  function mark(e) {
    var el = e.target;
    if (!el || !el.tagName) return;
    var tag = el.tagName;
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && tag !== 'SELECT') return;
    var type = (el.getAttribute('type') || '').toLowerCase();
    if (type === 'hidden' || type === 'submit' || type === 'button') return;
    window.__wwDirty = true;
    var now = Date.now();
    if (now - last < 500) return;
    last = now;
    try {
      if (window.chrome && window.chrome.webview && window.chrome.webview.postMessage) {
        window.chrome.webview.postMessage(JSON.stringify({ ww: 'dirty', dirty: true }));
      }
    } catch (err) {}
  }
  document.addEventListener('input', mark, true);
  document.addEventListener('change', mark, true);
  document.addEventListener('submit', function () { window.__wwDirty = false; }, true);
})();"#;

const COOKIE_BANNER_SCRIPT: &str = r#"(function () {
  if (window.__wwSiteExempt && window.__wwSiteExempt('cookie_banner')) return;
  var selectors = [
    '#cookie-banner', '#cookie-notice', '#cookie-consent', '#cookieConsent', '#cookieConsentBanner',
    '.cookie-banner', '.cookie-notice', '.cookie-consent', '.cookie-consent-banner', '.cookie-popup',
    '[id*="cookie-consent" i]', '[class*="cookie-consent" i]', '[id*="cookie-banner" i]', '[class*="cookie-banner" i]',
    '[id*="cookie-notice" i]', '[class*="cookie-notice" i]', '[data-testid*="cookie" i]',
    '#onetrust-banner-sdk', '#CybotCookiebotDialog', '#qc-cmp2-container', '.cc-window', '.cc-banner'
  ];
  var css = selectors.join(',') + '{display:none !important;}';
  function add() {
    try {
      var root = document.head || document.documentElement;
      if (!root) return;
      var old = document.querySelectorAll('style[data-waterwolf-cookie]');
      for (var i = 0; i < old.length; i++) old[i].remove();
      var el = document.createElement('style');
      el.setAttribute('data-waterwolf-cookie', '');
      el.textContent = css;
      root.appendChild(el);
    } catch (e) {}
  }
  if (document.documentElement) add();
  else document.addEventListener('DOMContentLoaded', add);
})();"#;

const FINGERPRINT_SCRIPT: &str = r#"(function () {
  if (window.__wwSiteExempt && window.__wwSiteExempt('fingerprint')) return;
  try {
    var seed = 0x9e3779b9;
    function noise() {
      seed ^= seed << 13; seed ^= seed >>> 17; seed ^= seed << 5;
      return ((seed >>> 0) % 3) - 1;
    }
    if (window.HTMLCanvasElement) {
      var origToDataURL = HTMLCanvasElement.prototype.toDataURL;
      HTMLCanvasElement.prototype.toDataURL = function () {
        try {
          var ctx = this.getContext('2d');
          if (ctx && this.width > 0 && this.height > 0) {
            var image = ctx.getImageData(0, 0, 1, 1);
            image.data[0] = Math.max(0, Math.min(255, image.data[0] + noise()));
            ctx.putImageData(image, 0, 0);
          }
        } catch (e) {}
        return origToDataURL.apply(this, arguments);
      };
    }
    if (navigator.hardwareConcurrency) {
      try { Object.defineProperty(navigator, 'hardwareConcurrency', { get: function () { return 4; }, configurable: true }); } catch (e) {}
    }
    if (navigator.plugins) {
      try { Object.defineProperty(navigator, 'plugins', { get: function () { return []; }, configurable: true }); } catch (e) {}
    }
  } catch (e) {}
})();"#;

/// Extract the main article into a clean reading view.
pub fn reader_script() -> &'static str {
    r#"(function () {
  if (window.__wwReaderActive) {
    try { location.reload(); } catch (e) {}
    return;
  }
  function score(el) {
    var text = (el.innerText || '').trim();
    if (text.length < 200) return 0;
    var links = el.querySelectorAll('a').length;
    var linkText = 0;
    var anchors = el.querySelectorAll('a');
    for (var i = 0; i < anchors.length; i++) linkText += (anchors[i].innerText || '').length;
    return text.length - linkText * 1.5 - links * 20 + el.querySelectorAll('p').length * 30;
  }
  var best = null, bestScore = 0;
  var candidates = document.querySelectorAll('article, main, [role="main"], section, div');
  for (var i = 0; i < candidates.length; i++) {
    var s = score(candidates[i]);
    if (s > bestScore) { bestScore = s; best = candidates[i]; }
  }
  if (!best) best = document.body;
  var title = document.title || '';
  var content = best.cloneNode(true);
  var remove = content.querySelectorAll('script,style,noscript,nav,aside,footer,header,form,iframe,button,svg,canvas,video,audio');
  for (var j = 0; j < remove.length; j++) remove[j].remove();
  var html = content.innerHTML;
  window.__wwReaderActive = true;
  document.documentElement.innerHTML = '<head><meta charset="utf-8"><title></title></head><body><div id="ww-reader"><h1></h1><div id="ww-reader-body"></div></div></body>';
  document.title = title;
  var h1 = document.querySelector('#ww-reader h1');
  if (h1) h1.textContent = title;
  var body = document.querySelector('#ww-reader-body');
  if (body) body.innerHTML = html;
  var style = document.createElement('style');
  style.textContent = 'body{margin:0;background:#f7f4ec;color:#222;}#ww-reader{max-width:760px;margin:0 auto;padding:32px 24px;font:18px/1.65 Georgia,serif;}#ww-reader h1{font-size:30px;line-height:1.25;margin:0 0 20px;}#ww-reader img{max-width:100%;height:auto;}#ww-reader pre{overflow:auto;}#ww-reader a{color:#1f5fa8;}';
  document.head.appendChild(style);
})();"#
}

/// Show the in-page video picker (or toggle PiP when one video is playing).
pub fn pip_script() -> &'static str {
    r#"(function () {
  if (typeof window.__wwPipPick === 'function') {
    window.__wwPipPick();
    return;
  }
  var videos = document.querySelectorAll('video');
  for (var j = 0; j < videos.length; j++) {
    var v = videos[j];
    if (document.pictureInPictureElement === v) {
      document.exitPictureInPicture().catch(function () {});
      return;
    }
    if (typeof v.requestPictureInPicture === 'function') {
      v.requestPictureInPicture().catch(function () {});
      return;
    }
  }
})();"#
}

/// Print only the current selection by temporarily hiding everything else.
pub fn print_selection_script() -> &'static str {
    r#"(function () {
  var sel = window.getSelection();
  if (!sel || sel.isCollapsed || !sel.toString().trim()) { window.print(); return; }
  var range = sel.getRangeAt(0);
  var wrapper = document.createElement('div');
  wrapper.id = 'ww-print-selection';
  wrapper.appendChild(range.cloneContents());
  var style = document.createElement('style');
  style.id = 'ww-print-style';
  style.textContent = '@media print { body > * { display: none !important; } #ww-print-selection { display: block !important; } }';
  document.head.appendChild(style);
  document.body.appendChild(wrapper);
  var cleanup = function () { try { wrapper.remove(); style.remove(); } catch (e) {} };
  window.addEventListener('afterprint', cleanup, { once: true });
  window.print();
  setTimeout(cleanup, 1500);
})();"#
}
