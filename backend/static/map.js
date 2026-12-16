(function () {
  'use strict';

  var T = JSON.parse(document.getElementById('texts').textContent);
  var FRANCE = [[-5.2, 41.3], [9.6, 51.1]];
  var COLORS = ['#2a9d8f', '#e9c46a', '#e76f51'];

  var card = document.getElementById('card');

  // Le tracé est chargé en parallèle du fond de carte : les statistiques
  // s'affichent même si les tuiles mettent du temps à venir.
  var trackPromise = fetch('/api/public/track').then(function (r) {
    if (!r.ok) throw new Error('HTTP ' + r.status);
    return r.json();
  });

  trackPromise.then(showStats, function () { showMessage(T.error); });

  var map = new maplibregl.Map({
    container: 'map',
    style: 'https://tiles.openfreemap.org/styles/positron',
    bounds: FRANCE,
    fitBoundsOptions: { padding: cardPadding() },
    attributionControl: { compact: true },
    dragRotate: false,
    pitchWithRotate: false
  });
  map.touchZoomRotate.disableRotation();
  map.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'bottom-right');

  map.on('load', function () {
    trackPromise.then(drawTrack).catch(function () {});
  });

  function drawTrack(data) {
    var days = data.features.filter(function (f) { return f.properties.kind === 'day'; });
    var last = data.features.find(function (f) { return f.properties.kind === 'last'; });
    if (!days.length && !last) {
      showMessage(T.empty);
      return;
    }

    map.addSource('track', {
      type: 'geojson',
      data: { type: 'FeatureCollection', features: days }
    });
    var round = { 'line-join': 'round', 'line-cap': 'round' };
    map.addLayer({
      id: 'track-casing',
      type: 'line',
      source: 'track',
      layout: round,
      paint: {
        'line-color': '#ffffff',
        'line-opacity': 0.9,
        'line-width': ['interpolate', ['linear'], ['zoom'], 5, 5, 12, 10]
      }
    });
    map.addLayer({
      id: 'track',
      type: 'line',
      source: 'track',
      layout: round,
      paint: {
        'line-color': ['interpolate', ['linear'], ['get', 't'],
          0, COLORS[0], 0.5, COLORS[1], 1, COLORS[2]],
        'line-width': ['interpolate', ['linear'], ['zoom'], 5, 3, 12, 6]
      }
    });

    var bounds = new maplibregl.LngLatBounds();
    days.forEach(function (f) {
      f.geometry.coordinates.forEach(function (line) {
        line.forEach(function (c) { bounds.extend(c); });
      });
    });

    if (last) {
      var coords = last.geometry.coordinates;
      bounds.extend(coords);
      var el = document.createElement('div');
      el.className = 'last-marker';
      var popup = new maplibregl.Popup({ offset: 14, closeButton: false, closeOnClick: false })
        .setDOMContent(popupContent(last.properties.recorded_at));
      new maplibregl.Marker({ element: el })
        .setLngLat(coords)
        .setPopup(popup)
        .addTo(map)
        .togglePopup();
    }

    map.fitBounds(bounds, { padding: cardPadding(), maxZoom: 11, duration: 0 });
  }

  function popupContent(recordedAt) {
    var box = document.createElement('div');
    var title = document.createElement('strong');
    title.textContent = T.last_position;
    var when = document.createElement('span');
    when.textContent = relativeTime(recordedAt);
    box.appendChild(title);
    box.appendChild(when);
    return box;
  }

  function relativeTime(ms) {
    var rtf = new Intl.RelativeTimeFormat(T.locale, { numeric: 'auto' });
    var hours = Math.round((ms - Date.now()) / 3600000);
    if (Math.abs(hours) < 48) return rtf.format(hours, 'hour');
    return rtf.format(Math.round(hours / 24), 'day');
  }

  function parseDate(s) {
    var p = s.split('-').map(Number);
    return new Date(p[0], p[1] - 1, p[2]);
  }

  function showStats(data) {
    var s = data.stats;
    if (!s || !s.first_date) return;
    var num = new Intl.NumberFormat(T.locale, { maximumFractionDigits: 0 });
    var shortDate = new Intl.DateTimeFormat(T.locale, { day: 'numeric', month: 'short' });
    document.getElementById('stat-km').textContent = num.format(s.distance_km);
    document.getElementById('stat-days').textContent = num.format(s.days);
    document.getElementById('stat-since').textContent = shortDate.format(parseDate(s.first_date));
    document.getElementById('stats').hidden = false;
    if (s.days > 1) {
      document.getElementById('legend-start').textContent = shortDate.format(parseDate(s.first_date));
      document.getElementById('legend-end').textContent = shortDate.format(parseDate(s.last_date));
      document.getElementById('legend').hidden = false;
    }
  }

  function showMessage(text) {
    var m = document.getElementById('message');
    m.textContent = text;
    m.hidden = false;
  }

  // Marge pour que le tracé ne passe pas sous la carte d'information.
  function cardPadding() {
    var r = card.getBoundingClientRect();
    var pad = { top: 40, right: 40, bottom: 40, left: 40 };
    if (window.innerWidth <= 600) {
      pad.bottom = Math.min(window.innerHeight - r.top + 20, window.innerHeight * 0.6);
    } else {
      pad.left = Math.min(r.right + 30, window.innerWidth * 0.5);
    }
    return pad;
  }
})();
