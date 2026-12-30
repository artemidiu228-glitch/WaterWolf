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
  if (typeof window.__wwVolume !== 'number') window.__wwVolume = 1;
  function apply(el, unmute) {
    if (!el || (el.tagName !== 'VIDEO' && el.tagName !== 'AUDIO')) return;
    var v = Number(window.__wwVolume);
    if (!(v >= 0)) v = 0;
    if (v > 1) v = 1;
    try {
      el.volume = v;
      if (unmute) el.muted = v <= 0;
    } catch (e) {}
  }
  function applyTree(root, unmute) {
    if (!root) return;
    try {
      var list = root.querySelectorAll ? root.querySelectorAll('video,audio') : [];
      for (var i = 0; i < list.length; i++) apply(list[i], unmute);
    } catch (e) {}
  }
  window.__wwSetVolume = function (v) {
    v = Number(v);
    if (!(v >= 0)) v = 0;
    if (v > 1) v = 1;
    window.__wwVolume = v;
    applyTree(document, true);
    return v;
  };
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
    if std::env::var_os("WATERWOLF_FPS_LOG").is_some() {
        push_wrapped(&mut script, FPS_LOG_SCRIPT);
    }
    script
}

/// Settings-dependent script registered through CDP
/// `Page.addScriptToEvaluateOnNewDocument`, so changing theme-level page
/// preferences, cosmetic rules, userscripts or the password manager applies to
/// future navigations without recreating the WebView.
pub fn dynamic_script(settings: &crate::settings::Settings) -> String {
    let mut script = String::new();
    script.push_str("window.__wwSpellcheck = ");
    script.push_str(if settings.spellcheck_enabled { "true" } else { "false" });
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
    if !settings.page_font.is_empty() {
        let css = font_css(&settings.page_font);
        let css_json = serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".to_owned());
        let font_script = format!(
            "(function(){{var css={css_json};function add(){{var root=document.head||document.body;if(!root)return;var old=document.querySelectorAll('style[data-waterwolf-font]');for(var i=0;i<old.length;i++)old[i].remove();var el=document.createElement('style');el.setAttribute('data-waterwolf-font','');el.textContent=css;root.appendChild(el);}}if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',add);else add();}})();"
        );
        push_wrapped(&mut script, &font_script);
    }
    if settings.user_scripts_enabled {
        let scripts = crate::userscripts::load_scripts();
        if !scripts.is_empty() {
            script.push_str(&crate::userscripts::injection_script(&scripts));
            script.push('\n');
        }
    }
    script
}

/// Runtime part of `dynamic_script` applied to the already loaded document.
pub fn dynamic_runtime_script(settings: &crate::settings::Settings) -> String {
    let mut script = String::new();
    script.push_str("window.__wwSpellcheck = ");
    script.push_str(if settings.spellcheck_enabled { "true" } else { "false" });
    script.push_str(";\n");
    push_wrapped(&mut script, SPELLCHECK_SCRIPT);
    if settings.adblock_enabled && settings.adblock_cosmetic_enabled {
        let rules = crate::adblock::cosmetic_rules_json();
        let css_script = COSMETIC_SCRIPT.replace("__WW_COSMETIC_RULES__", &rules);
        push_wrapped(&mut script, &css_script);
    } else {
        script.push_str("(function(){var old=document.querySelectorAll('style[data-waterwolf-cosmetic]');for(var i=0;i<old.length;i++)old[i].remove();})();\n");
    }
    if !settings.page_font.is_empty() {
        let css = font_css(&settings.page_font);
        let css_json = serde_json::to_string(&css).unwrap_or_else(|_| "\"\"".to_owned());
        script.push_str(&format!(
            "(function(){{function add(){{var root=document.head||document.body;if(!root)return;var old=document.querySelectorAll('style[data-waterwolf-font]');for(var i=0;i<old.length;i++)old[i].remove();var el=document.createElement('style');el.setAttribute('data-waterwolf-font','');el.textContent={css_json};root.appendChild(el);}}if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',add);else add();}})();\n"
        ));
    } else {
        script.push_str("(function(){var old=document.querySelectorAll('style[data-waterwolf-font]');for(var i=0;i<old.length;i++)old[i].remove();})();\n");
    }
    script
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
  function apply(el) {
    if (!el || !el.tagName) return;
    var tag = el.tagName;
    if (tag !== 'INPUT' && tag !== 'TEXTAREA' && !el.isContentEditable) return;
    if (tag === 'INPUT') {
      var type = (el.getAttribute('type') || 'text').toLowerCase();
      if (type === 'password' || type === 'email' || type === 'number' || type === 'checkbox' || type === 'radio') return;
    }
    try { el.spellcheck = enabled; } catch (e) {}
  }
  function applyAll() {
    var list = document.querySelectorAll('input, textarea, [contenteditable]');
    for (var i = 0; i < list.length; i++) apply(list[i]);
  }
  document.addEventListener('focusin', function (e) { apply(e.target); }, true);
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', applyAll);
  else applyAll();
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

