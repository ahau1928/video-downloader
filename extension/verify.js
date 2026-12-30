// Only the exact watch page opened for a pending desktop verification is eligible.
(() => {
  const link = location.href;
  if (window.top !== window || !/^https:\/\/www\.youtube\.com\/watch\?v=[A-Za-z0-9_-]{11}#vd-verify(?:-auto)?=[0-9a-f]{32}$/.test(link)) return;

  const expires = Date.now() + 10 * 60 * 1000;
  const events = new AbortController();
  let sample;
  function stop() {
    clearInterval(timer);
    events.abort();
  }
  function changed() {
    if (location.href !== link || Date.now() >= expires) stop();
  }
  function reset() { sample = undefined; }
  function inspect() {
    changed();
    if (events.signal.aborted) return;
    if (document.visibilityState !== 'visible') return reset();
    const player = document.getElementById('movie_player');
    if (!player || player.matches('.ad-showing, .ad-interrupting')) return reset();
    const video = player.querySelector('video.html5-main-video');
    if (!video || video.paused || video.ended || video.seeking || video.error ||
        video.readyState < 2 || !Number.isFinite(video.currentTime)) return reset();
    const box = video.getBoundingClientRect();
    if (box.width <= 0 || box.height <= 0 || box.right <= 0 || box.bottom <= 0 ||
        box.left >= window.innerWidth || box.top >= window.innerHeight ||
        (video.checkVisibility && !video.checkVisibility({checkOpacity: true, checkVisibilityCSS: true}))) return reset();

    // Require continuous forward playback. A seek, a replaced player, or a
    // suspended tab must start a fresh observation period.
    const now = performance.now();
    const delta = sample ? video.currentTime - sample.position : 0;
    const elapsed = sample ? now - sample.at : 0;
    if (!sample || sample.video !== video || elapsed > 1500 || delta <= 0 ||
        delta > elapsed / 1000 * video.playbackRate * 1.5 + 0.1) {
      sample = {video, start: now, at: now, position: video.currentTime};
      return;
    }
    sample.at = now;
    sample.position = video.currentTime;
    if (now - sample.start < 1500) return;
    stop();
    // Playback is a hint. The desktop must still validate the pending request.
    chrome.runtime.sendMessage({type: 'vd-playing'}).catch(() => {});
  }

  const timer = setInterval(inspect, 500);
  const options = {signal: events.signal};
  window.addEventListener('pagehide', stop, options);
  window.addEventListener('hashchange', changed, options);
  window.addEventListener('popstate', changed, options);
  window.navigation?.addEventListener('currententrychange', changed, options);
  document.addEventListener('yt-navigate-finish', changed, options);
  document.addEventListener('visibilitychange', reset, options);
  document.addEventListener('seeking', reset, {...options, capture: true});
  inspect();
})();
