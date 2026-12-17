// Prépare les données des tests : un post publié avec une photo et une
// vidéo, un post pas encore publié (délai de 48 h), et trois jours de
// trajet (Pau → Biarritz → Mont-de-Marsan) déjà publics.
const { test, expect } = require('@playwright/test');
const { authorApi, saveSeed, uuid, fixture } = require('./helpers');

const H = 3600 * 1000;

test('données de test', async ({ baseURL }) => {
  const api = await authorApi(baseURL);
  await api.post('/api/v1/settings', { public_delay_hours: 48 });

  const photoId = uuid();
  const photo = await api.ctx.post(`/api/v1/photos?client_id=${photoId}`, {
    headers: { 'Content-Type': 'image/jpeg' },
    data: fixture('photo.jpg'),
  });
  expect(photo.ok()).toBeTruthy();
  const photoDto = await photo.json();

  // Vidéo envoyée comme le fait l'appli : un morceau, puis l'aperçu.
  const videoId = uuid();
  const clip = fixture('clip.mp4');
  const put = await api.ctx.put(`/api/v1/videos/${videoId}?offset=0`, {
    headers: { 'Content-Type': 'application/octet-stream' },
    data: clip,
  });
  expect(put.ok()).toBeTruthy();
  const finish = await api.ctx.post(`/api/v1/videos/${videoId}/finish?duration_ms=2000`, {
    headers: { 'Content-Type': 'image/jpeg' },
    data: fixture('poster.jpg'),
  });
  expect(finish.ok()).toBeTruthy();
  const videoDto = await finish.json();

  const now = Date.now();
  const published = await api.post('/api/v1/posts', {
    client_id: uuid(),
    title: 'Arrivés à Pau !',
    body: 'On voit les **Pyrénées** depuis le boulevard.',
    lat: 43.2951,
    lon: -0.3708,
    happened_at: now - 72 * H,
    photos: [
      { id: photoDto.id, caption: 'Le boulevard des Pyrénées' },
      { id: videoDto.id, caption: '' },
    ],
  });
  const unpublished = await api.post('/api/v1/posts', {
    client_id: uuid(),
    title: 'Pas encore en ligne',
    body: 'Ce post attend le délai de 48 heures.',
    lat: 43.48,
    lon: -1.55,
    happened_at: now - H,
    photos: [],
  });
  // Le trajet, comme l'envoie l'appli : un point toutes les 2 minutes en
  // route, toutes les 30 minutes à l'arrêt. Il y a 6 jours à midi : Pau →
  // Biarritz, une nuit ; le lendemain Biarritz → Mont-de-Marsan, une nuit.
  const day = 24 * H;
  const start = Math.floor(now / day) * day - 6 * day + 11 * H;
  const points = [];
  const add = (t, lat, lon) =>
    points.push({ client_id: uuid(), recorded_at: t, lat, lon, accuracy: 8, altitude: 100 });
  const drive = (a, b, t0, minutes) => {
    for (let k = 0; k <= minutes / 2; k++) {
      const f = (k * 2) / minutes;
      add(t0 + k * 2 * 60000, a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f);
    }
  };
  const stay = (p, t0, t1) => {
    for (let t = t0; t <= t1; t += 30 * 60000) add(t, p[0], p[1]);
  };
  const PAU = [43.2951, -0.3708];
  const BIARRITZ = [43.4832, -1.5586];
  const MONT_DE_MARSAN = [43.8902, -0.4998];
  drive(PAU, BIARRITZ, start, 80);
  stay(BIARRITZ, start + 2 * H, start + day - 2 * H);
  drive(BIARRITZ, MONT_DE_MARSAN, start + day - H, 90);
  stay(MONT_DE_MARSAN, start + day + H, start + 2 * day);
  await api.post('/api/v1/points', { points });

  await api.dispose();
  saveSeed({ published: published.id, unpublished: unpublished.id });
});
