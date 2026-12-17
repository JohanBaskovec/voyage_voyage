// Outils partagés par les tests du site.
const fs = require('fs');
const path = require('path');
const crypto = require('crypto');
const { request } = require('@playwright/test');

const STATE = path.join(__dirname, '..', '.state', 'seed.json');
const PASSWORD = 'un mot de passe solide';

/** Client de l'API des auteurs (comme l'appli), connecté avec un jeton. */
async function authorApi(baseURL, username = 'johan') {
  const anon = await request.newContext({ baseURL });
  const res = await anon.post('/api/v1/login', {
    data: { username, password: PASSWORD, device_name: 'e2e' },
  });
  if (!res.ok()) throw new Error('login ' + res.status());
  const { token } = await res.json();
  await anon.dispose();
  const ctx = await request.newContext({
    baseURL,
    extraHTTPHeaders: { Authorization: 'Bearer ' + token },
  });
  // Raccourcis qui échouent clairement si le serveur répond une erreur.
  const call = async (method, url, data) => {
    const r = await ctx.fetch(url, { method, data });
    if (!r.ok()) throw new Error(`${method} ${url} → ${r.status()} ${await r.text()}`);
    return r.status() === 204 ? null : r.json();
  };
  return {
    ctx,
    get: (url) => call('GET', url),
    post: (url, data) => call('POST', url, data ?? {}),
    del: (url) => call('DELETE', url),
    dispose: () => ctx.dispose(),
  };
}

function saveSeed(data) {
  fs.mkdirSync(path.dirname(STATE), { recursive: true });
  fs.writeFileSync(STATE, JSON.stringify(data, null, 2));
}

function seed() {
  return JSON.parse(fs.readFileSync(STATE, 'utf8'));
}

/**
 * Les tuiles du fond de carte viennent d'OpenFreeMap : on les bloque pour
 * que les tests ne dépendent pas d'Internet. Le tracé, les posts et les
 * panneaux fonctionnent sans elles.
 */
async function offlineMap(pageOrContext) {
  await pageOrContext.route(/tiles\.openfreemap\.org/, (route) => route.abort());
}

/** Erreurs JavaScript non rattrapées pendant un test. */
function collectErrors(page) {
  const errors = [];
  page.on('pageerror', (e) => errors.push(String(e)));
  return errors;
}

const uuid = () => crypto.randomUUID();
const fixture = (name) => fs.readFileSync(path.join(__dirname, '..', 'fixtures', name));

module.exports = { authorApi, saveSeed, seed, offlineMap, collectErrors, uuid, fixture, PASSWORD };
