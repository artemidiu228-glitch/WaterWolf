//! Compatibility shims injected into every page as Servo user scripts.
//!
//! Servo 0.9 ships a minimal Web Animations implementation: `Element.animate()`
//! exists, but `Animation` has no playback methods (`play()`, `pause()`,
//! `cancel()`, …), no `playState` and no `getAnimations()`. Sites built on
//! React (for example GitHub's signed-out homepage) call those methods inside
//! effects; the thrown `TypeError` sends React into an endless update loop
//! ("Maximum update depth exceeded", React error #185) and the page stays
//! blank. The shim only fills in members that are missing, so once Servo
//! implements them natively it becomes a no-op.

use servo::UserScript;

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
/// DOM selection, scrolls it into view and returns `"index/total"` (or
/// `"0/0"`). `__wwClearFind()` clears the selection.
const FIND_SCRIPT: &str = r#"(function () {
  var state = { query: '', matches: [], index: 0 };
  function collect() {
    var root = document.body || document.documentElement;
    if (!root) return [];
    var nodes = [];
    var walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT, {
      acceptNode: function (node) {
        var parent = node.parentElement;
        if (!parent) return NodeFilter.FILTER_REJECT;
        var tag = parent.tagName;
        if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEXTAREA') {
          return NodeFilter.FILTER_REJECT;
        }
        if (!node.nodeValue) return NodeFilter.FILTER_REJECT;
        return NodeFilter.FILTER_ACCEPT;
      }
    });
    var node;
    while ((node = walker.nextNode())) nodes.push(node);
    return nodes;
  }
  function build(query) {
    state.query = query;
    state.matches = [];
    state.index = 0;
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
  function highlight() {
    var match = state.matches[state.index];
    if (!match) return;
    try {
      var range = document.createRange();
      range.setStart(match.node, match.start);
      range.setEnd(match.node, match.end);
      var selection = window.getSelection();
      if (selection) {
        selection.removeAllRanges();
        selection.addRange(range);
      }
      var rect = range.getBoundingClientRect();
      if (rect && (rect.top < 0 || rect.bottom > window.innerHeight)) {
        window.scrollBy(0, rect.top - window.innerHeight / 2);
      }
    } catch (e) {}
  }
  window.__wwFind = function (query, dir) {
    query = String(query === undefined || query === null ? '' : query);
    if (!query) {
      state.query = '';
      state.matches = [];
      state.index = 0;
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
    highlight();
    return (state.index + 1) + '/' + total;
  };
  window.__wwClearFind = function () {
    state.query = '';
    state.matches = [];
    state.index = 0;
    try {
      var selection = window.getSelection();
      if (selection) selection.removeAllRanges();
    } catch (e) {}
    return '';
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
      console.log('ww-fps fps=' + Math.round(frames * 1000 / dt) +
        ' videos=' + videos.length + ' playing=' + playing +
        ' muted=' + muted + ' host=' + location.host);
      frames = 0;
      last = t;
    }
    requestAnimationFrame(tick);
  }
  requestAnimationFrame(tick);
})();"#;

pub fn user_scripts() -> Vec<UserScript> {
    let mut scripts = vec![
        UserScript::new(WEB_ANIMATIONS_SHIM.to_owned(), None),
        UserScript::new(FIND_SCRIPT.to_owned(), None),
    ];
    if std::env::var_os("WATERWOLF_FPS_LOG").is_some() {
        scripts.push(UserScript::new(FPS_LOG_SCRIPT.to_owned(), None));
    }
    scripts
}
