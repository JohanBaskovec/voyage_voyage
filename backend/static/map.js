(function () {
  'use strict';

  var T = JSON.parse(document.getElementById('texts').textContent);
  var LANG = document.body.dataset.lang || 'fr';
  var FRANCE = [[-5.2, 41.3], [9.6, 51.1]];
  // Couleur du tracé selon le mode de déplacement (gris : inconnu).
  var MODES = ['foot', 'bike', 'vehicle', 'train'];
  var MODE_COLORS = { foot: '#2a9d8f', bike: '#e09f3e', vehicle: '#3d6fa8', train: '#8e5aa8' };
  var UNKNOWN_COLOR = '#8a7f72';
  var TRACK_LAYERS = ['track-casing', 'track', 'track-gap'];

  var card = document.getElementById('card');
  var panel = document.getElementById('post');
  var lightbox = document.getElementById('lightbox');
  var statsPanel = document.getElementById('stats-panel');

  function getJson(url) {
    return fetch(url).then(function (r) {
      if (!r.ok) throw new Error('HTTP ' + r.status);
      return r.json();
    });
  }

  // Le tracé et les posts sont chargés en parallèle du fond de carte : les
  // statistiques s'affichent même si les tuiles mettent du temps à venir.
  var trackPromise = getJson('/api/public/track');
  var postsPromise = getJson('/api/public/posts').catch(function () {
    return { features: [] };
  });
  trackPromise.then(showStats, function () { showMessage(T.error); });
  var statsPromise = getJson('/api/public/stats');
  statsPromise.then(function (s) { initStats(s); }, function () {});

  var map = new maplibregl.Map({
    container: 'map',
    style: 'https://tiles.openfreemap.org/styles/positron',
    bounds: FRANCE,
    fitBoundsOptions: { padding: mapPadding() },
    attributionControl: { compact: true },
    dragRotate: false,
    pitchWithRotate: false
  });
  map.touchZoomRotate.disableRotation();
  map.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'bottom-right');

  // Les couches ajoutées plus tard (départements, jour choisi) attendent
  // que le fond de carte soit prêt.
  var mapIsReady = false;
  var mapReady = new Promise(function (resolve) {
    map.on('load', function () { mapIsReady = true; resolve(); });
  });

  // Post demandé par l'adresse (/fr/p/12), ouvert à la fin du script.
  var initialPost = Number(document.body.dataset.openPost) || null;

  map.on('load', function () {
    var track = trackPromise.then(drawTrack).catch(function () { return null; });

    var posts = postsPromise.then(drawPosts);
    Promise.all([track, posts]).then(function (r) {
      var bounds = r[0] || new maplibregl.LngLatBounds();
      var postFeatures = r[1];
      postFeatures.forEach(function (f) { bounds.extend(f.geometry.coordinates); });
      if (!r[0] && !postFeatures.length) {
        showMessage(T.empty);
        return;
      }
      if (initialPost) {
        var f = postFeatures.find(function (p) { return p.properties.id === initialPost; });
        if (f) {
          map.jumpTo({ center: f.geometry.coordinates, zoom: 11, padding: mapPadding() });
          return;
        }
      }
      if (!bounds.isEmpty()) {
        map.fitBounds(bounds, { padding: mapPadding(), maxZoom: 11, duration: 0 });
      }
    });
  });

  // -------------------------------------------------------------------------
  // Tracé

  /** Dessine le tracé et renvoie son emprise (ou null s'il est vide). */
  function drawTrack(data) {
    var days = data.features.filter(function (f) { return f.properties.kind === 'day'; });
    var last = data.features.find(function (f) { return f.properties.kind === 'last'; });
    if (!days.length && !last) return null;

    map.addSource('track', {
      type: 'geojson',
      data: { type: 'FeatureCollection', features: days }
    });
    var round = { 'line-join': 'round', 'line-cap': 'round' };
    var color = ['match', ['coalesce', ['get', 'mode'], ''],
      'foot', MODE_COLORS.foot, 'bike', MODE_COLORS.bike,
      'vehicle', MODE_COLORS.vehicle, 'train', MODE_COLORS.train, UNKNOWN_COLOR];
    var solid = ['!', ['get', 'gap']];
    map.addLayer({
      id: 'track-casing',
      type: 'line',
      source: 'track',
      filter: solid,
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
      filter: solid,
      layout: round,
      paint: {
        'line-color': color,
        'line-width': ['interpolate', ['linear'], ['zoom'], 5, 3, 12, 6]
      }
    });
    // Trous dans l'enregistrement : on ne sait pas par où nous sommes passés.
    map.addLayer({
      id: 'track-gap',
      type: 'line',
      source: 'track',
      filter: ['get', 'gap'],
      layout: { 'line-join': 'round' },
      paint: {
        'line-color': color,
        'line-width': ['interpolate', ['linear'], ['zoom'], 5, 2, 12, 4],
        'line-dasharray': [1.5, 1.5]
      }
    });
    // Toucher le tracé montre la journée.
    ['track', 'track-gap'].forEach(function (id) {
      map.on('click', id, function (e) {
        if (!e.features.length || depsShown) return;
        var date = e.features[0].properties.date;
        showDay(date);
      });
      map.on('mouseenter', id, function () { map.getCanvas().style.cursor = 'pointer'; });
      map.on('mouseleave', id, function () { map.getCanvas().style.cursor = ''; });
    });

    var bounds = new maplibregl.LngLatBounds();
    days.forEach(function (f) {
      f.geometry.coordinates.forEach(function (c) { bounds.extend(c); });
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
    return bounds;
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

  // -------------------------------------------------------------------------
  // Marqueurs des posts, regroupés quand ils se chevauchent

  var markers = {};

  function drawPosts(data) {
    var features = data.features || [];
    if (!features.length) return features;
    map.addSource('posts', {
      type: 'geojson',
      data: data,
      cluster: true,
      clusterRadius: 44,
      clusterMaxZoom: 15,
      // Vignette du groupe : celle du premier post qui en a une.
      clusterProperties: {
        thumb: [['coalesce', ['accumulated'], ['get', 'thumb']], ['get', 'thumb']]
      }
    });
    // Couche invisible : nécessaire pour que la source soit calculée.
    map.addLayer({
      id: 'posts-anchor',
      type: 'circle',
      source: 'posts',
      paint: { 'circle-radius': 0, 'circle-opacity': 0 }
    });
    map.on('render', syncMarkers);
    syncMarkers();
    return features;
  }

  function syncMarkers() {
    if (!map.getSource('posts') || !map.isSourceLoaded('posts')) return;
    var seen = {};
    map.querySourceFeatures('posts').forEach(function (f) {
      var p = f.properties;
      var key = p.cluster ? 'c' + p.cluster_id : 'p' + p.id;
      if (seen[key]) return;
      seen[key] = true;
      if (!markers[key]) {
        markers[key] = new maplibregl.Marker({ element: markerElement(f) })
          .setLngLat(f.geometry.coordinates)
          .addTo(map);
      }
    });
    Object.keys(markers).forEach(function (key) {
      if (!seen[key]) {
        markers[key].remove();
        delete markers[key];
      }
    });
  }

  function markerElement(f) {
    var p = f.properties;
    var el = document.createElement('button');
    el.type = 'button';
    el.className = 'post-marker' + (p.thumb ? '' : ' post-marker-text') + (p.has_video ? ' has-video' : '');
    if (p.thumb) {
      var img = document.createElement('img');
      img.src = p.thumb;
      img.alt = '';
      img.loading = 'lazy';
      el.appendChild(img);
    }
    if (p.cluster) {
      var count = document.createElement('span');
      count.className = 'post-marker-count';
      count.textContent = p.point_count;
      el.appendChild(count);
      el.setAttribute('aria-label', p.point_count + ' posts');
      el.addEventListener('click', function (e) {
        e.stopPropagation();
        map.getSource('posts').getClusterExpansionZoom(p.cluster_id).then(function (zoom) {
          map.easeTo({ center: f.geometry.coordinates, zoom: zoom + 0.5 });
        });
      });
    } else {
      el.setAttribute('aria-label', p.title || p.excerpt || '');
      el.title = p.title || '';
      el.addEventListener('click', function (e) {
        e.stopPropagation();
        openPost(p.id, { push: true, center: f.geometry.coordinates });
      });
    }
    return el;
  }

  // -------------------------------------------------------------------------
  // Panneau de lecture

  var currentPost = null;
  var longDate = new Intl.DateTimeFormat(T.locale, {
    weekday: 'long', day: 'numeric', month: 'long', year: 'numeric'
  });

  var closeBtn = document.getElementById('post-close');
  closeBtn.setAttribute('aria-label', T.close);
  closeBtn.textContent = '×';
  closeBtn.addEventListener('click', function () { closePost(true); });

  function openPost(id, opts) {
    closeStats();
    currentPost = id;
    if (opts.push) history.pushState({ post: id }, '', '/' + LANG + '/p/' + id);
    panel.classList.add('loading');
    panel.hidden = false;
    document.body.classList.add('post-open');
    if (opts.center) {
      map.easeTo({ center: opts.center, padding: mapPadding(), duration: 600 });
    }
    getJson('/api/public/posts/' + id).then(function (post) {
      if (currentPost !== id) return;
      renderPost(post);
      if (!opts.center && opts.push) {
        map.easeTo({ center: [post.lon, post.lat], padding: mapPadding(), duration: 600 });
      }
    }, function () {
      if (currentPost !== id) return;
      renderError();
    });
  }

  function renderPost(post) {
    panel.classList.remove('loading');
    document.getElementById('post-scroll').scrollTop = 0;
    document.getElementById('post-meta').textContent =
      longDate.format(new Date(post.happened_at)) + ' · ' + T.by + ' ' + post.author;
    var title = document.getElementById('post-title');
    title.textContent = post.title;
    title.hidden = !post.title;
    // HTML produit et nettoyé par le serveur (voir markdown.rs).
    var body = document.getElementById('post-body');
    body.innerHTML = post.html;
    body.querySelectorAll('.yt-play').forEach(function (b) { b.setAttribute('aria-label', T.play_video); });
    var site = document.querySelector('h1').textContent;
    document.title = post.title ? post.title + ' · ' + site : site;
    loadComments(post.id);

    var gallery = document.getElementById('post-gallery');
    gallery.textContent = '';
    gallery.hidden = !post.photos.length;
    gallery.classList.toggle('single', post.photos.length === 1);
    post.photos.forEach(function (ph) {
      var fig = document.createElement('figure');
      var btn = document.createElement('button');
      btn.type = 'button';
      var img = document.createElement('img');
      img.src = ph.url;
      img.alt = ph.caption || '';
      img.width = ph.width;
      img.height = ph.height;
      img.loading = 'lazy';
      img.decoding = 'async';
      btn.appendChild(img);
      if (ph.kind === 'video') {
        btn.classList.add('video');
        btn.setAttribute('aria-label', T.play_video);
        var play = document.createElement('span');
        play.className = 'play';
        btn.appendChild(play);
        if (ph.duration_ms) {
          var dur = document.createElement('span');
          dur.className = 'duration';
          dur.textContent = formatDuration(ph.duration_ms);
          btn.appendChild(dur);
        }
      }
      btn.addEventListener('click', function () { openLightbox(ph); });
      fig.appendChild(btn);
      if (ph.caption) {
        var cap = document.createElement('figcaption');
        cap.textContent = ph.caption;
        fig.appendChild(cap);
      }
      gallery.appendChild(fig);
    });
  }

  function renderError() {
    panel.classList.remove('loading');
    document.getElementById('comments').hidden = true;
    document.getElementById('post-gallery').hidden = true;
    document.getElementById('post-meta').textContent = '';
    document.getElementById('post-title').hidden = true;
    document.getElementById('post-body').textContent = T.post_error;
  }

  function closePost(push) {
    if (!currentPost) return;
    currentPost = null;
    panel.hidden = true;
    document.body.classList.remove('post-open');
    document.title = document.querySelector('h1').textContent;
    if (push) history.pushState({}, '', '/' + LANG + '/');
  }

  window.addEventListener('popstate', function (e) {
    var id = e.state && e.state.post;
    if (id) openPost(id, { push: false });
    else closePost(false);
  });

  var lbImg = document.getElementById('lightbox-img');
  var lbVideo = document.getElementById('lightbox-video');
  var lbClose = document.getElementById('lightbox-close');
  lbClose.textContent = '×';
  lbClose.setAttribute('aria-label', T.close);

  function openLightbox(ph) {
    var video = ph.kind === 'video';
    lbImg.hidden = video;
    lbVideo.hidden = !video;
    if (video) {
      lbVideo.poster = ph.url;
      lbVideo.src = ph.video_url;
      lbVideo.play().catch(function () {});
      lbImg.removeAttribute('src');
    } else {
      lbImg.src = ph.url;
      lbImg.alt = ph.caption || '';
    }
    var cap = document.getElementById('lightbox-caption');
    cap.textContent = ph.caption || '';
    cap.hidden = !ph.caption;
    lightbox.hidden = false;
  }

  function closeLightbox() {
    lightbox.hidden = true;
    lbVideo.pause();
    lbVideo.removeAttribute('src');
    lbVideo.load();
  }

  // Un clic sur la vidéo sert à la piloter, pas à fermer.
  lightbox.addEventListener('click', function (e) {
    if (e.target !== lbVideo) closeLightbox();
  });
  document.addEventListener('keydown', function (e) {
    if (e.key !== 'Escape') return;
    if (!lightbox.hidden) closeLightbox();
    else if (!statsPanel.hidden) closeStats();
    else closePost(true);
  });

  // Vidéos YouTube : le lecteur n'est chargé qu'au clic.
  document.getElementById('post-body').addEventListener('click', function (e) {
    var btn = e.target.closest('.yt-play');
    if (!btn) return;
    var box = btn.parentNode;
    var frame = document.createElement('iframe');
    frame.src = 'https://www.youtube-nocookie.com/embed/' + encodeURIComponent(box.dataset.id) + '?autoplay=1&rel=0';
    frame.title = 'YouTube';
    frame.allow = 'autoplay; encrypted-media; picture-in-picture; fullscreen';
    frame.allowFullscreen = true;
    frame.referrerPolicy = 'strict-origin-when-cross-origin';
    box.textContent = '';
    box.appendChild(frame);
  });

  function formatDuration(ms) {
    var s = Math.round(ms / 1000);
    return Math.floor(s / 60) + ':' + String(s % 60).padStart(2, '0');
  }

  // -------------------------------------------------------------------------
  // Session (invités connectés) et commentaires

  var session = { user: null };
  var sessionPromise = getJson('/api/v1/web/session').then(function (s) {
    session = s;
    renderSession();
  }, function () {});

  function link(href, text) {
    var a = document.createElement('a');
    a.href = href;
    a.textContent = text;
    return a;
  }

  function renderSession() {
    var nav = document.getElementById('session');
    nav.textContent = '';
    var here = location.pathname;
    if (!session.user) {
      nav.appendChild(link('/' + LANG + '/login?next=' + encodeURIComponent(here), T.login));
    } else {
      var hello = document.createElement('span');
      hello.textContent = T.hello + ' ' + session.user.display_name;
      nav.appendChild(hello);
      if (!session.is_author) {
        var msg = link('/' + LANG + '/messages', T.write_to_us);
        if (session.unread_messages > 0) {
          var badge = document.createElement('span');
          badge.className = 'badge';
          badge.textContent = session.unread_messages;
          msg.appendChild(badge);
        }
        nav.appendChild(msg);
      }
      nav.appendChild(link('/' + LANG + '/account', T.account));
    }
    nav.hidden = false;
  }

  var commentsSection = document.getElementById('comments');
  var commentList = document.getElementById('comment-list');
  var commentForm = document.getElementById('comment-form');
  var commentBody = document.getElementById('comment-body');
  var commentError = commentForm.querySelector('.form-error');
  commentBody.placeholder = T.comment_placeholder;
  commentBody.setAttribute('aria-label', T.comment_placeholder);
  document.getElementById('comment-submit').textContent = T.publish;
  document.getElementById('comment-note').textContent = T.public_note;
  var commentDate = new Intl.DateTimeFormat(T.locale, {
    day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit'
  });

  // keep : rechargement après un envoi, sans faire clignoter la section.
  function loadComments(postId, keep) {
    if (!keep) {
      commentsSection.hidden = true;
      commentError.hidden = true;
    }
    Promise.all([getJson('/api/public/posts/' + postId + '/comments'), sessionPromise]).then(function (r) {
      if (currentPost !== postId) return;
      renderComments(postId, r[0].comments);
    }, function () {});
  }

  function renderComments(postId, comments) {
    document.getElementById('comments-title').textContent =
      T.comments + (comments.length ? ' (' + comments.length + ')' : '');
    commentList.textContent = '';
    if (!comments.length) {
      var none = document.createElement('li');
      none.className = 'comment-empty';
      none.textContent = T.no_comments;
      commentList.appendChild(none);
    }
    comments.forEach(function (c) {
      var li = document.createElement('li');
      li.className = 'comment' + (c.is_author ? ' by-author' : '');
      var meta = document.createElement('p');
      meta.className = 'comment-meta';
      var name = document.createElement('strong');
      name.textContent = c.author;
      meta.appendChild(name);
      if (c.is_author) {
        var tag = document.createElement('span');
        tag.className = 'comment-tag';
        tag.textContent = T.traveller;
        meta.appendChild(tag);
      }
      meta.appendChild(document.createTextNode(' · ' + commentDate.format(new Date(c.created_at))));
      var me = session.user;
      if (me && (me.id === c.user_id || session.is_author)) {
        var del = document.createElement('button');
        del.type = 'button';
        del.className = 'comment-delete';
        del.textContent = T.delete;
        del.addEventListener('click', function () { deleteComment(postId, c.id); });
        meta.appendChild(del);
      }
      var body = document.createElement('p');
      body.className = 'comment-body';
      body.textContent = c.body;
      li.appendChild(meta);
      li.appendChild(body);
      commentList.appendChild(li);
    });
    commentForm.hidden = !session.user;
    commentForm.dataset.post = postId;
    var loginP = document.getElementById('comment-login');
    loginP.hidden = !!session.user;
    if (!session.user) {
      loginP.textContent = T.comments_invite_only + ' ';
      loginP.appendChild(link('/' + LANG + '/login?next=' + encodeURIComponent(location.pathname), T.login));
    }
    commentsSection.hidden = false;
  }

  function sendJson(method, url, body) {
    return fetch(url, {
      method: method,
      credentials: 'same-origin',
      headers: body ? { 'Content-Type': 'application/json' } : {},
      body: body ? JSON.stringify(body) : undefined
    }).then(function (r) {
      if (r.status === 204) return null;
      return r.json().catch(function () { return {}; }).then(function (data) {
        if (!r.ok) {
          var err = new Error(data.error || 'HTTP ' + r.status);
          err.status = r.status;
          err.code = data.error;
          throw err;
        }
        return data;
      });
    }, function () {
      var err = new Error('network');
      err.code = 'network';
      throw err;
    });
  }

  function errorText(err) {
    if (err.code === 'network') return T.errors.network;
    if (err.status === 401) return T.errors.session_expired;
    if (err.status === 429) return T.errors.rate_limited;
    return T.errors[err.code] || T.errors.generic;
  }

  commentForm.addEventListener('submit', function (e) {
    e.preventDefault();
    var postId = Number(commentForm.dataset.post);
    if (commentForm.classList.contains('busy')) return;
    if (!commentBody.value.trim()) {
      commentError.textContent = T.errors.empty;
      commentError.hidden = false;
      return;
    }
    commentForm.classList.add('busy');
    commentError.hidden = true;
    sendJson('POST', '/api/v1/posts/' + postId + '/comments', { body: commentBody.value }).then(function () {
      commentBody.value = '';
      loadComments(postId, true);
    }, function (err) {
      commentError.textContent = errorText(err);
      commentError.hidden = false;
    }).then(function () {
      commentForm.classList.remove('busy');
    });
  });

  commentBody.addEventListener('keydown', function (e) {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) commentForm.requestSubmit();
  });

  function deleteComment(postId, id) {
    if (!window.confirm(T.delete_confirm)) return;
    sendJson('DELETE', '/api/v1/comments/' + id).then(function () {
      loadComments(postId, true);
    }, function (err) {
      window.alert(errorText(err));
    });
  }

  // Ouvert sans attendre la carte (une fois toutes les variables prêtes).
  if (initialPost) {
    history.replaceState({ post: initialPost }, '');
    openPost(initialPost, { push: false });
  }

  // -------------------------------------------------------------------------
  // Statistiques et carte des départements

  var S = T.stats;
  var stats = null;
  var trackDays = [];
  var depsShown = false;
  var legendShown = false;
  var depsLoaded = null;
  var shortDay = new Intl.DateTimeFormat(T.locale, { day: 'numeric', month: 'short' });
  var fullDay = new Intl.DateTimeFormat(T.locale, { weekday: 'long', day: 'numeric', month: 'long' });
  var num0 = new Intl.NumberFormat(T.locale, { maximumFractionDigits: 0 });
  var plural = new Intl.PluralRules(T.locale);
  var DEP_COLORS = { crossed: '#e9c46a', slept: '#e76f51' };

  function fill(template, values) {
    return template.replace(/\{(\w+)\}/g, function (m, k) { return values[k]; });
  }
  function nights(n) {
    return fill(plural.select(n) === 'one' ? S.night_one : S.night_other, { n: n });
  }
  function daysText(n) {
    return fill(plural.select(n) === 'one' ? S.day_one : S.day_other, { n: n });
  }
  function el(tag, cls, text) {
    var e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text !== undefined) e.textContent = text;
    return e;
  }
  function capitalize(t) { return t.charAt(0).toUpperCase() + t.slice(1); }
  function isMobile() { return window.innerWidth <= 600; }

  var statsClose = document.getElementById('stats-close');
  statsClose.textContent = '×';
  statsClose.setAttribute('aria-label', T.close);
  statsClose.addEventListener('click', function () { closeStats(); });

  document.getElementById('view-switch').setAttribute('aria-label', S.view_label);
  document.getElementById('view-route').textContent = S.view_route;
  document.getElementById('view-deps').textContent = S.view_departements;
  document.getElementById('open-stats').textContent = S.open;
  document.getElementById('legend-crossed').textContent = S.crossed;
  document.getElementById('legend-slept').textContent = S.slept;
  var chipClose = document.getElementById('day-chip-close');
  chipClose.textContent = '×';
  chipClose.setAttribute('aria-label', S.whole_route);
  chipClose.addEventListener('click', clearDay);
  var dayPrev = document.getElementById('day-prev');
  var dayNext = document.getElementById('day-next');
  dayPrev.textContent = '‹';
  dayNext.textContent = '›';
  dayPrev.setAttribute('aria-label', S.previous_day);
  dayNext.setAttribute('aria-label', S.next_day);
  dayPrev.addEventListener('click', function () { stepDay(-1); });
  dayNext.addEventListener('click', function () { stepDay(1); });
  var shownDay = null;

  function initStats(data) {
    stats = data;
    if (!data.first_date) return;
    trackPromise.then(function (t) {
      trackDays = t.features.filter(function (f) { return f.properties.kind === 'day'; });
    });
    mapReady.then(function () { drawNights(data.nights); });
    document.getElementById('card-actions').hidden = false;
    document.getElementById('view-route').addEventListener('click', function () { setView(false); });
    document.getElementById('view-deps').addEventListener('click', function () { setView(true); });
    document.getElementById('open-stats').addEventListener('click', openStats);
    // Lien direct vers la carte des départements (bouton de l'appli).
    if (location.hash === '#departements') setView(true);
  }

  // Carte des départements -------------------------------------------------

  function setView(deps) {
    depsShown = deps;
    document.getElementById('view-route').setAttribute('aria-pressed', String(!deps));
    document.getElementById('view-deps').setAttribute('aria-pressed', String(deps));
    document.getElementById('legend-deps').hidden = !deps;
    document.getElementById('legend').hidden = deps || !legendShown;
    if (deps) {
      clearDay();
      loadDeps().then(function () {
        if (!depsShown) return;
        ['deps-fill', 'deps-line'].forEach(function (id) { map.setLayoutProperty(id, 'visibility', 'visible'); });
        fitDeps(stats.departements.list.map(function (d) { return d.code; }));
      });
    } else if (depsLoaded && map.getLayer('deps-fill')) {
      ['deps-fill', 'deps-line'].forEach(function (id) { map.setLayoutProperty(id, 'visibility', 'none'); });
      if (depPopup) depPopup.remove();
    }
  }

  var depFeatures = {};
  var depPopup = null;

  function loadDeps() {
    if (depsLoaded) return depsLoaded;
    var visits = {};
    stats.departements.list.forEach(function (d) { visits[d.code] = d; });
    depsLoaded = Promise.all([getJson(document.body.dataset.departements), mapReady]).then(function (r) {
      var geo = r[0];
      geo.features.forEach(function (f) {
        var v = visits[f.properties.code];
        f.properties.status = v ? v.status : 'none';
        depFeatures[f.properties.code] = f;
      });
      map.addSource('deps', { type: 'geojson', data: geo, attribution: S.source });
      var below = map.getLayer('track-casing') ? 'track-casing' : undefined;
      map.addLayer({
        id: 'deps-fill',
        type: 'fill',
        source: 'deps',
        paint: {
          'fill-color': ['match', ['get', 'status'],
            'slept', DEP_COLORS.slept, 'crossed', DEP_COLORS.crossed, '#ffffff'],
          'fill-opacity': ['match', ['get', 'status'], 'none', 0.05, 0.5]
        }
      }, below);
      map.addLayer({
        id: 'deps-line',
        type: 'line',
        source: 'deps',
        paint: { 'line-color': '#8a7f72', 'line-opacity': 0.5, 'line-width': 0.8 }
      }, below);
      map.on('click', 'deps-fill', function (e) {
        var f = e.features[0];
        showDepPopup(f.properties.code, e.lngLat);
      });
      map.on('mouseenter', 'deps-fill', function () { map.getCanvas().style.cursor = 'pointer'; });
      map.on('mouseleave', 'deps-fill', function () { map.getCanvas().style.cursor = ''; });
    });
    return depsLoaded;
  }

  function showDepPopup(code, lngLat) {
    var f = depFeatures[code];
    if (!f) return;
    var v = stats.departements.list.find(function (d) { return d.code === code; });
    var box = el('div', 'dep-popup');
    box.appendChild(el('strong', '', f.properties.nom + ' (' + code + ')'));
    if (v) {
      box.appendChild(el('span', '', v.nights ? fill(S.slept_nights, { nights: nights(v.nights) }) : S.crossed));
      box.appendChild(el('span', '', fill(S.first_visit, { date: shortDay.format(parseDate(v.first_date)) })
        + ' · ' + daysText(v.days)));
    }
    if (depPopup) depPopup.remove();
    depPopup = new maplibregl.Popup({ offset: 8, closeButton: false })
      .setLngLat(lngLat || depCenter(f))
      .setDOMContent(box)
      .addTo(map);
  }

  function depBounds(f) {
    var b = new maplibregl.LngLatBounds();
    f.geometry.coordinates.forEach(function (poly) {
      poly[0].forEach(function (c) { b.extend(c); });
    });
    return b;
  }
  function depCenter(f) { return depBounds(f).getCenter(); }

  function fitDeps(codes) {
    var b = new maplibregl.LngLatBounds();
    codes.forEach(function (c) {
      if (depFeatures[c]) b.extend(depBounds(depFeatures[c]));
    });
    if (!b.isEmpty()) map.fitBounds(b, { padding: mapPadding(), maxZoom: 8, duration: 600 });
  }

  // Panneau « Le voyage en chiffres » ---------------------------------------

  var statsRendered = false;

  function openStats() {
    if (currentPost) closePost(true);
    if (!statsRendered) renderStats();
    statsPanel.hidden = false;
    document.body.classList.add('post-open');
    document.getElementById('stats-scroll').scrollTop = 0;
    statsClose.focus();
  }

  function closeStats() {
    if (statsPanel.hidden) return;
    statsPanel.hidden = true;
    if (!currentPost) document.body.classList.remove('post-open');
  }

  /** Sur téléphone, le panneau cache la carte : on le ferme pour montrer. */
  function revealMap() {
    if (isMobile()) closeStats();
  }

  function renderStats() {
    statsRendered = true;
    var s = stats;
    document.getElementById('stats-title').textContent = S.title;
    var big = document.getElementById('big-stats');
    var d = s.departements;
    [
      [num0.format(s.days), S.days],
      [num0.format(s.distance_km), S.km],
      s.climb_m ? [num0.format(s.climb_m), S.climb] : null,
      [fill(S.of_total, { n: d.crossed, total: d.total }), S.departements_crossed],
      [String(d.slept), S.departements_slept],
      [num0.format(s.posts), S.posts],
      [num0.format(s.photos), S.photos],
      [num0.format(s.videos), S.videos]
    ].filter(Boolean).forEach(function (pair) {
      var div = el('div');
      div.appendChild(el('dt', '', pair[1]));
      div.appendChild(el('dd', '', pair[0]));
      big.appendChild(div);
    });

    document.getElementById('chart-title').textContent = S.chart_title;
    document.getElementById('chart-hint').textContent = S.chart_hint;
    renderChart(s.daily);

    document.getElementById('records-title').textContent = S.records;
    renderRecords(s.records);

    var depsTitle = document.getElementById('deps-title');
    var depsList = document.getElementById('deps-list');
    depsTitle.textContent = S.our_departements;
    depsTitle.hidden = !d.list.length;
    ['slept', 'crossed'].forEach(function (status) {
      var items = d.list.filter(function (v) { return v.status === status; });
      if (!items.length) return;
      var group = el('p', 'deps-group');
      group.appendChild(el('span', 'swatch ' + status));
      group.appendChild(el('strong', '', capitalize(status === 'slept' ? S.slept : S.crossed)));
      group.appendChild(document.createTextNode(' — '));
      items.forEach(function (v, i) {
        var b = el('button', 'link-btn', v.name);
        b.type = 'button';
        b.title = v.nights ? nights(v.nights) : daysText(v.days);
        b.addEventListener('click', function () {
          revealMap();
          setView(true);
          loadDeps().then(function () {
            fitDeps([v.code]);
            showDepPopup(v.code);
          });
        });
        group.appendChild(b);
        if (i < items.length - 1) group.appendChild(document.createTextNode(', '));
      });
      depsList.appendChild(group);
    });
    document.getElementById('stats-footnote').textContent = S.footnote;
  }

  var SVG = 'http://www.w3.org/2000/svg';

  function renderChart(daily) {
    var box = document.getElementById('chart');
    var caption = document.getElementById('chart-caption');
    if (!daily.length) return;
    var max = Math.max.apply(null, daily.map(function (d) { return d.km; })) || 1;
    var W = 100, H = 40, n = daily.length, gap = n > 60 ? 0 : 0.25;
    var svg = document.createElementNS(SVG, 'svg');
    svg.setAttribute('viewBox', '0 0 ' + W + ' ' + H);
    svg.setAttribute('preserveAspectRatio', 'none');
    svg.setAttribute('role', 'group');
    svg.setAttribute('aria-label', S.chart_title);
    var bw = W / n;
    daily.forEach(function (d, i) {
      var h = Math.max(d.km / max * (H - 1), d.km > 0 ? 0.6 : 0.2);
      var r = document.createElementNS(SVG, 'rect');
      r.setAttribute('x', (i * bw + bw * gap / 2).toFixed(3));
      r.setAttribute('width', (bw * (1 - gap)).toFixed(3));
      r.setAttribute('y', (H - h).toFixed(3));
      r.setAttribute('height', h.toFixed(3));
      r.setAttribute('tabindex', '0');
      r.setAttribute('role', 'button');
      var label = dayText(d);
      r.setAttribute('aria-label', label);
      r.dataset.date = d.date;
      var title = document.createElementNS(SVG, 'title');
      title.textContent = label;
      r.appendChild(title);
      r.addEventListener('mouseenter', function () { caption.textContent = label; });
      r.addEventListener('focus', function () { caption.textContent = label; });
      r.addEventListener('click', function () { showDay(d.date); });
      r.addEventListener('keydown', function (e) {
        if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); showDay(d.date); }
      });
      svg.appendChild(r);
    });
    box.appendChild(svg);
    var axis = el('div', 'chart-axis');
    axis.appendChild(el('span', '', shortDay.format(parseDate(daily[0].date))));
    axis.appendChild(el('span', '', num0.format(max) + ' km max'));
    axis.appendChild(el('span', '', shortDay.format(parseDate(daily[n - 1].date))));
    box.appendChild(axis);
  }

  // Un jour du trajet mis en avant ----------------------------------------

  /** « Mardi 15 décembre · 85 km · ↗ 320 m » (le dénivelé à pied et à vélo). */
  function dayText(d) {
    var parts = [capitalize(fullDay.format(parseDate(d.date))), num0.format(d.km || 0) + ' km'];
    if (d.climb_m) parts.push(climbText(d.climb_m));
    return parts.join(' · ');
  }

  function climbText(m) {
    return '\u2197\u00a0' + num0.format(m) + '\u00a0m';
  }

  function dayStats(date) {
    return (stats && stats.daily.find(function (x) { return x.date === date; })) || { date: date, km: 0 };
  }

  /** Le jour d'avant ou d'après (seulement ceux où le tracé existe). */
  function stepDay(dir) {
    if (!stats || !shownDay) return;
    var dates = stats.daily.map(function (d) { return d.date; }).filter(hasTrack);
    var i = dates.indexOf(shownDay) + dir;
    if (i >= 0 && i < dates.length) showDay(dates[i]);
  }

  function hasTrack(date) {
    return trackDays.some(function (f) { return f.properties.date === date; });
  }

  function showDay(date) {
    if (depsShown) setView(false);
    shownDay = date;
    markBar(date);
    document.getElementById('day-chip-text').textContent = dayText(dayStats(date));
    document.getElementById('day-chip').hidden = false;
    var dates = stats ? stats.daily.map(function (d) { return d.date; }).filter(hasTrack) : [];
    dayPrev.disabled = dates.indexOf(date) <= 0;
    dayNext.disabled = dates.indexOf(date) === -1 || dates.indexOf(date) >= dates.length - 1;
    revealMap();
    mapReady.then(function () { highlightDay(date); });
  }

  /** La barre du jour choisi, foncée dans le graphique. */
  function markBar(date) {
    document.querySelectorAll('#chart rect').forEach(function (r) {
      r.classList.toggle('chosen', r.dataset.date === date);
    });
  }

  /** Le jour choisi bien visible, le reste du tracé estompé. */
  function highlightDay(date) {
    if (document.getElementById('day-chip').hidden) return;
    var isDay = ['==', ['get', 'date'], date];
    if (map.getLayer('track')) {
      map.setPaintProperty('track-casing', 'line-opacity', ['case', isDay, 0.9, 0.3]);
      map.setPaintProperty('track', 'line-opacity', ['case', isDay, 1, 0.25]);
      map.setPaintProperty('track-gap', 'line-opacity', ['case', isDay, 1, 0.25]);
    }
    var b = new maplibregl.LngLatBounds();
    trackDays.forEach(function (f) {
      if (f.properties.date !== date) return;
      f.geometry.coordinates.forEach(function (c) { b.extend(c); });
    });
    if (!b.isEmpty()) map.fitBounds(b, { padding: mapPadding(), maxZoom: 13, duration: 600 });
  }

  function clearDay() {
    document.getElementById('day-chip').hidden = true;
    shownDay = null;
    markBar(null);
    if (mapIsReady && map.getLayer('track')) {
      map.setPaintProperty('track-casing', 'line-opacity', 0.9);
      map.setPaintProperty('track', 'line-opacity', 1);
      map.setPaintProperty('track-gap', 'line-opacity', 1);
    }
  }

  // Nuits : une tente là où nous avons dormi ------------------------------

  var TENT = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3 2 20h20L12 3Z" fill="currentColor"/>' +
    '<path d="M12 9.5 8.2 20h7.6L12 9.5Z" fill="#fffaf2"/><path d="M12 3v2" stroke="currentColor" stroke-width="2"/></svg>';

  function drawNights(list) {
    if (!list || !list.length) return;
    var short = new Intl.DateTimeFormat(T.locale, { day: 'numeric', month: 'long' });
    list.forEach(function (n) {
      var from = parseDate(n.from);
      var to = new Date(from.getFullYear(), from.getMonth(), from.getDate() + n.nights);
      var text = fill(n.nights > 1 ? S.night_place_many : S.night_place,
        { nights: nights(n.nights), from: short.format(from), to: short.format(to) });
      var el = document.createElement('div');
      el.className = 'tent-marker';
      el.innerHTML = TENT;
      el.setAttribute('role', 'img');
      el.setAttribute('aria-label', text);
      var popup = new maplibregl.Popup({ offset: 12, closeButton: false }).setText(text);
      new maplibregl.Marker({ element: el, anchor: 'bottom' })
        .setLngLat([n.lon, n.lat])
        .setPopup(popup)
        .addTo(map);
    });
    // Vue de toute la France : trop de tentes, on les cache.
    var toggle = function () { map.getContainer().classList.toggle('hide-tents', map.getZoom() < 7); };
    map.on('zoomend', toggle);
    toggle();
  }

  // Records ----------------------------------------------------------------

  var placeMarker = null;

  function showPlace(p, label) {
    if (depsShown) setView(false);
    revealMap();
    if (placeMarker) placeMarker.remove();
    var box = el('div');
    box.appendChild(el('strong', '', label));
    box.appendChild(el('span', '', placeText(p)));
    placeMarker = new maplibregl.Marker({ color: '#1f2a30', scale: 0.8 })
      .setLngLat([p.lon, p.lat])
      .setPopup(new maplibregl.Popup({ offset: 24, closeButton: false }).setDOMContent(box))
      .addTo(map)
      .togglePopup();
    map.easeTo({ center: [p.lon, p.lat], zoom: Math.max(map.getZoom(), 9), padding: mapPadding(), duration: 600 });
  }

  function placeText(p) {
    var parts = [];
    if (p.altitude_m != null) parts.push('≈ ' + num0.format(p.altitude_m) + ' m');
    parts.push(p.departement || S.abroad);
    parts.push(shortDay.format(parseDate(p.date)));
    return parts.join(' · ');
  }

  function renderRecords(r) {
    var list = document.getElementById('records');
    function item(label, value, onClick) {
      var li = el('li');
      var b = el('button', 'record');
      b.type = 'button';
      b.appendChild(el('span', 'record-label', label));
      b.appendChild(el('span', 'record-value', value));
      b.addEventListener('click', onClick);
      li.appendChild(b);
      list.appendChild(li);
    }
    if (r.longest_day) {
      var ld = r.longest_day;
      item(S.longest_day, num0.format(ld.km) + ' km · ' + shortDay.format(parseDate(ld.date)),
        function () { showDay(ld.date); });
    }
    if (r.biggest_climb) {
      var bc = r.biggest_climb;
      item(S.biggest_climb, climbText(bc.climb_m) + ' · ' + shortDay.format(parseDate(bc.date)),
        function () { showDay(bc.date); });
    }
    if (r.longest_stay) {
      var st = r.longest_stay;
      var range = st.from === st.to ? shortDay.format(parseDate(st.from))
        : shortDay.formatRange(parseDate(st.from), parseDate(st.to));
      item(S.longest_stay, nights(st.nights) + ' · ' + (st.departement || S.abroad) + ' · ' + range,
        function () { showPlace({ lat: st.lat, lon: st.lon, date: st.from, departement: st.departement }, S.longest_stay); });
    }
    [['highest', S.highest], ['north', S.north], ['south', S.south], ['east', S.east], ['west', S.west]]
      .forEach(function (k) {
        var p = r[k[0]];
        if (p) item(k[1], placeText(p), function () { showPlace(p, k[1]); });
      });
    document.getElementById('records-title').hidden = !list.children.length;
  }

  // -------------------------------------------------------------------------
  // Carte d'information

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
    renderLegend(data.features.filter(function (f) { return f.properties.kind === 'day'; }));
  }

  /** Légende des couleurs : seulement les modes présents sur le tracé. */
  function renderLegend(days) {
    var legend = document.getElementById('legend');
    var present = {};
    var gap = false;
    days.forEach(function (f) {
      if (f.properties.mode) present[f.properties.mode] = true;
      if (f.properties.gap) gap = true;
    });
    legend.textContent = '';
    MODES.forEach(function (m) {
      if (!present[m]) return;
      legend.appendChild(legendItem(MODE_COLORS[m], T.stats['mode_' + m], false));
    });
    if (gap) legend.appendChild(legendItem(UNKNOWN_COLOR, T.stats.mode_gap, true));
    legendShown = legend.children.length > 0;
    legend.hidden = !legendShown || depsShown;
  }

  function legendItem(color, label, dashed) {
    var item = document.createElement('span');
    var line = document.createElement('i');
    line.className = dashed ? 'line dashed' : 'line';
    line.style.color = color;
    item.appendChild(line);
    item.appendChild(document.createTextNode(label));
    return item;
  }

  function showMessage(text) {
    var m = document.getElementById('message');
    m.textContent = text;
    m.hidden = false;
  }

  // Marges pour que le tracé ne passe pas sous la carte d'information ou
  // sous le panneau d'un post.
  function mapPadding() {
    var pad = { top: 50, right: 50, bottom: 50, left: 50 };
    var mobile = window.innerWidth <= 600;
    var open = document.querySelector('.post-panel:not([hidden])');
    var postOpen = !!open;
    if (mobile) {
      var r = (open || card).getBoundingClientRect();
      pad.bottom = Math.min(window.innerHeight - r.top + 40, window.innerHeight * 0.7);
    } else {
      var c = card.getBoundingClientRect();
      pad.left = Math.min(c.right + 30, window.innerWidth * 0.4);
      if (postOpen) {
        pad.right = Math.min(window.innerWidth - open.getBoundingClientRect().left + 30, window.innerWidth * 0.5);
      }
    }
    return pad;
  }
})();
