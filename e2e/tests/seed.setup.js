// Prépare les données des tests : un post publié avec une photo et une
// vidéo, un post pas encore publié (délai de 48 h).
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
  await api.dispose();
  saveSeed({ published: published.id, unpublished: unpublished.id });
});
