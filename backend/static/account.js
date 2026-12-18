// Pages des invités : connexion, lien d'invitation, messages, mon compte.
(function () {
  'use strict';

  var T = JSON.parse(document.getElementById('texts').textContent);
  var page = document.body.dataset.page;
  var lang = document.body.dataset.lang;

  // -------------------------------------------------------------------------
  // Outils

  function api(method, url, body) {
    var opts = { method: method, credentials: 'same-origin', headers: {} };
    if (body !== undefined) {
      opts.headers['Content-Type'] = 'application/json';
      opts.body = JSON.stringify(body);
    }
    return fetch(url, opts).then(function (r) {
      if (r.status === 204) return null;
      return r.json().catch(function () { return {}; }).then(function (data) {
        if (!r.ok) {
          var err = new Error(data.error || 'http ' + r.status);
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

  function errorText(err, on401) {
    if (err.code === 'network') return T.errors.network;
    if (err.status === 401) return on401 || T.errors.session_expired;
    if (err.status === 429) return T.errors.rate_limited;
    return T.errors[err.code] || T.errors.generic;
  }

  function showError(form, text) {
    var p = form.querySelector('.form-error');
    var ok = form.querySelector('.form-ok');
    if (ok) ok.hidden = true;
    p.textContent = text || '';
    p.hidden = !text;
  }

  function showOk(form, text) {
    showError(form, '');
    var ok = form.querySelector('.form-ok');
    ok.textContent = text;
    ok.hidden = false;
  }

  // Empêche les doubles envois pendant une requête.
  function submitting(form, on) {
    form.querySelectorAll('button, input, textarea').forEach(function (el) {
      if (el.type !== 'checkbox') el.disabled = on;
    });
    form.classList.toggle('busy', on);
  }

  function onSubmit(form, handler) {
    form.addEventListener('submit', function (e) {
      e.preventDefault();
      if (form.classList.contains('busy')) return;
      showError(form, '');
      // Lu avant de désactiver les champs : FormData ignore les champs désactivés.
      var v = values(form);
      submitting(form, true);
      Promise.resolve(v)
        .then(handler)
        .catch(function (err) { showError(form, errorText(err)); })
        .then(function () { submitting(form, false); });
    });
  }

  function values(form) {
    var out = {};
    new FormData(form).forEach(function (v, k) { out[k] = v; });
    return out;
  }

  // Cases « Afficher le mot de passe ».
  document.querySelectorAll('.show-pw').forEach(function (box) {
    box.addEventListener('change', function () {
      box.form.querySelectorAll('input[name=password], input[name=current], input[name=new], input[name=confirm]').forEach(function (input) {
        input.type = box.checked ? 'text' : 'password';
      });
    });
  });

  // Les deux saisies du nouveau mot de passe doivent être identiques.
  // Renvoie true (et affiche l'erreur) si elles diffèrent.
  function mismatch(form, password, confirm) {
    if (password === confirm) return false;
    showError(form, T.errors.password_mismatch);
    setTimeout(function () { form.elements.confirm.focus(); }, 0);
    return true;
  }

  // Page d'où l'on vient (après connexion) : même origine uniquement.
  function nextUrl() {
    var next = new URLSearchParams(location.search).get('next');
    if (next) {
      try {
        var u = new URL(next, location.origin);
        if (u.origin === location.origin && u.pathname.indexOf('//') !== 0) {
          return u.href;
        }
      } catch (e) {}
    }
    return '/' + lang + '/';
  }

  function toLogin() {
    location.replace('/' + lang + '/login?next=' + encodeURIComponent(location.pathname));
  }

  function formatDate(ms, withTime) {
    var opts = { day: 'numeric', month: 'long', year: 'numeric' };
    if (withTime) { opts.hour = '2-digit'; opts.minute = '2-digit'; opts.year = undefined; }
    return new Date(ms).toLocaleString(T.locale, opts);
  }

  // Session requise (messages, compte).
  function withSession(then) {
    api('GET', '/api/v1/web/session').then(function (s) {
      if (!s.user) return toLogin();
      document.getElementById('needs-session').hidden = false;
      then(s);
    }, function () {
      document.querySelector('.lead').textContent = T.errors.network;
    });
  }

  // -------------------------------------------------------------------------
  // Connexion

  if (page === 'login') {
    var loginForm = document.getElementById('login-form');
    onSubmit(loginForm, function (v) {
      if (!v.username.trim() || !v.password) return showError(loginForm, T.errors.unauthorized);
      return api('POST', '/api/v1/web/login', v).then(function () {
        location.replace(nextUrl());
      }, function (err) {
        showError(loginForm, errorText(err, T.errors.unauthorized));
      });
    });
    var next = new URLSearchParams(location.search).get('next');
    if (next) {
      var other = document.getElementById('other-lang');
      other.href += '?next=' + encodeURIComponent(next);
    }
  }

  // -------------------------------------------------------------------------
  // Lien d'invitation ou de nouveau mot de passe : /join#jeton

  if (page === 'join') {
    var token = location.hash.slice(1);
    document.getElementById('other-lang').href += location.hash;
    var show = function (id) {
      ['join-checking', 'join-invalid', 'join-invite', 'join-reset'].forEach(function (s) {
        document.getElementById(s).hidden = s !== id;
      });
    };
    var check = token
      ? api('POST', '/api/v1/join/check', { token: token })
      : Promise.reject({ status: 404 });
    check.then(function (info) {
      if (info.kind === 'reset') {
        document.getElementById('reset-username').textContent = info.username;
        document.querySelector('#reset-form input[name=username]').value = info.username;
        show('join-reset');
      } else {
        show('join-invite');
      }
    }, function (err) {
      if (err.code === 'network' || err.status === 429) {
        document.querySelector('#join-checking .lead').textContent = errorText(err, T.errors.network);
      } else {
        show('join-invalid');
      }
    });

    var done = function () { location.replace('/' + lang + '/'); };
    var failed = function (err) {
      if (err.status === 404) return show('join-invalid');
      throw err;
    };

    var inviteForm = document.getElementById('invite-form');
    // Propose un identifiant à partir du nom, tant qu'on ne l'a pas modifié.
    var userInput = inviteForm.elements.username;
    var userTouched = false;
    userInput.addEventListener('input', function () { userTouched = true; });
    inviteForm.elements.display_name.addEventListener('input', function (e) {
      if (userTouched) return;
      userInput.value = e.target.value
        .normalize('NFD').replace(/[\u0300-\u036f]/g, '')
        .toLowerCase().trim()
        .replace(/[^a-z0-9._-]+/g, '.').replace(/^[.]+|[.]+$/g, '')
        .slice(0, 32);
    });
    onSubmit(inviteForm, function (v) {
      if (mismatch(inviteForm, v.password, v.confirm)) return;
      delete v.confirm;
      v.token = token;
      return api('POST', '/api/v1/join', v).then(done, failed);
    });

    var resetForm = document.getElementById('reset-form');
    onSubmit(resetForm, function (v) {
      if (mismatch(resetForm, v.password, v.confirm)) return;
      return api('POST', '/api/v1/join', { token: token, password: v.password }).then(done, failed);
    });
  }

  // -------------------------------------------------------------------------
  // Messages

  if (page === 'messages') {
    var thread = document.getElementById('thread');
    var msgForm = document.getElementById('message-form');

    var render = function (messages) {
      thread.textContent = '';
      if (!messages.length) {
        var empty = document.createElement('p');
        empty.className = 'thread-empty';
        empty.textContent = T.no_messages;
        thread.appendChild(empty);
        return;
      }
      messages.forEach(function (m) {
        var item = document.createElement('div');
        item.className = 'bubble' + (m.from_visitor ? ' mine' : '');
        var meta = document.createElement('p');
        meta.className = 'bubble-meta';
        meta.textContent = (m.from_visitor ? T.you : m.sender) + ' · ' + formatDate(m.created_at, true);
        var body = document.createElement('p');
        body.className = 'bubble-body';
        body.textContent = m.body;
        item.appendChild(meta);
        item.appendChild(body);
        thread.appendChild(item);
      });
      var last = thread.lastElementChild;
      if (last) last.scrollIntoView({ block: 'nearest' });
    };

    withSession(function (s) {
      if (s.is_author) {
        msgForm.hidden = true;
        var p = document.createElement('p');
        p.className = 'thread-empty';
        p.textContent = T.authors_use_app;
        thread.appendChild(p);
        return;
      }
      api('GET', '/api/v1/messages').then(function (r) { render(r.messages); }, function (err) {
        if (err.status === 401) return toLogin();
        showError(msgForm, errorText(err));
      });
    });

    var bodyInput = document.getElementById('message-body');
    onSubmit(msgForm, function () {
      if (!bodyInput.value.trim()) return showError(msgForm, T.errors.empty);
      return api('POST', '/api/v1/messages', { body: bodyInput.value }).then(function (r) {
        bodyInput.value = '';
        render(r.messages);
      });
    });
    // Ctrl+Entrée envoie.
    bodyInput.addEventListener('keydown', function (e) {
      if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) msgForm.requestSubmit();
    });
  }

  // -------------------------------------------------------------------------
  // Mon compte

  if (page === 'account') {
    var profileForm = document.getElementById('profile-form');
    var passwordForm = document.getElementById('password-form');
    var deleteForm = document.getElementById('delete-form');

    var accountInfo = null;
    function renderSummary() {
      if (!accountInfo) return;
      document.getElementById('account-summary').textContent =
        accountInfo.display_name + ' · ' + accountInfo.username + ' · ' + T.member_since + ' ' + formatDate(accountInfo.created_at);
    }

    withSession(function () {
      api('GET', '/api/v1/account').then(function (a) {
        accountInfo = {
          display_name: a.user.display_name,
          username: a.user.username,
          created_at: a.created_at
        };
        renderSummary();
        profileForm.elements.display_name.value = a.user.display_name;
        passwordForm.elements.username.value = a.user.username;
        document.getElementById('delete-section').hidden = a.is_author;
      }, function (err) {
        if (err.status === 401) toLogin();
      });
    });

    onSubmit(profileForm, function (v) {
      return api('POST', '/api/v1/account/profile', v).then(function (r) {
        profileForm.elements.display_name.value = r.display_name;
        if (accountInfo) {
          accountInfo.display_name = r.display_name;
          renderSummary();
        }
        showOk(profileForm, T.saved);
      });
    });

    onSubmit(passwordForm, function (v) {
      if (mismatch(passwordForm, v.new, v.confirm)) return;
      return api('POST', '/api/v1/account/password', { current: v.current, new: v.new }).then(function () {
        passwordForm.elements.current.value = '';
        passwordForm.elements.new.value = '';
        passwordForm.elements.confirm.value = '';
        showOk(passwordForm, T.saved);
      });
    });

    document.getElementById('logout').addEventListener('click', function () {
      api('POST', '/api/v1/web/logout').catch(function () {}).then(function () {
        location.replace('/' + lang + '/');
      });
    });

    onSubmit(deleteForm, function (v) {
      if (!window.confirm(T.delete_confirm)) return;
      return api('DELETE', '/api/v1/account', v).then(function () {
        location.replace('/' + lang + '/');
      });
    });
  }
})();
