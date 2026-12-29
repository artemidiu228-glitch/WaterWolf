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

pub fn user_scripts() -> Vec<UserScript> {
    vec![UserScript::new(WEB_ANIMATIONS_SHIM.to_owned(), None)]
}
