(function () {
  function text(value, fallback) {
    return typeof value === 'string' && value.trim() !== '' ? value : fallback;
  }

  function setText(id, value) {
    var el = document.getElementById(id);
    if (el) el.textContent = value;
  }

  function apply(info) {
    if (!info || typeof info !== 'object') return;
    setText('card-name', text(info.name, '未知设备'));
    setText('card-address', text(info.address, '—'));
    if (typeof info.latency_ms === 'number') {
      setText('card-latency', info.latency_ms <= 0 ? '<1 ms' : info.latency_ms + ' ms');
    } else {
      setText('card-latency', '—');
    }
  }

  window.__setRemoteCard = apply;
  if (window.__pendingRemoteCard) apply(window.__pendingRemoteCard);
})();
