// La carte publique et la lecture d'un post (visiteur non connecté).
const { test, expect } = require('@playwright/test');
const { seed, offlineMap, collectErrors } = require('./helpers');

let errors;
test.beforeEach(async ({ page }) => {
  await offlineMap(page);
  errors = collectErrors(page);
});
test.afterEach(() => {
  expect(errors, 'erreurs JavaScript').toEqual([]);
});

test('seuls les posts publiés sont sur la carte', async ({ request }) => {
  const { published, unpublished } = seed();
  const res = await request.get('/api/public/posts');
  const ids = (await res.json()).features.map((f) => f.properties.id);
  expect(ids).toContain(published);
  expect(ids).not.toContain(unpublished);
  const feature = (await (await request.get('/api/public/posts')).json()).features.find(
    (f) => f.properties.id === published,
  );
  expect(feature.properties.photo_count).toBe(2);
  expect(feature.properties.has_video).toBe(true);
});

test('un post pas encore publié est introuvable', async ({ page, request }) => {
  const { unpublished } = seed();
  const res = await page.goto(`/fr/p/${unpublished}`);
  expect(res.status()).toBe(404);
  expect((await request.get(`/api/public/posts/${unpublished}`)).status()).toBe(404);
  expect((await request.get(`/api/public/posts/${unpublished}/comments`)).status()).toBe(404);
});

test('un lien direct ouvre le post, avec ses photos et sa vidéo', async ({ page }) => {
  const { published } = seed();
  await page.goto(`/fr/p/${published}`);
  const panel = page.locator('#post');
  await expect(panel).toBeVisible();
  await expect(page.locator('#post-title')).toHaveText('Arrivés à Pau !');
  await expect(page.locator('#post-meta')).toContainText('par Johan');
  await expect(page.locator('#post-body strong')).toHaveText('Pyrénées');
  await expect(page.locator('#post-gallery figure')).toHaveCount(2);
  await expect(page.locator('#post-gallery figcaption')).toHaveText('Le boulevard des Pyrénées');
  await expect(page.locator('#post-gallery .duration')).toHaveText('0:02');
  await expect(page).toHaveTitle(/Arrivés à Pau/);
  // Aperçu pour les partages (WhatsApp, etc.).
  await expect(page.locator('meta[property="og:image"]')).toHaveAttribute('content', /\/media\/.+\.jpg$/);

  // Commentaires (d'autres tests en ajoutent) : invitation à se connecter,
  // pas de formulaire.
  await expect(page.locator('#comments-title')).toHaveText(/^Commentaires/);
  await expect(page.locator('#comment-form')).toBeHidden();
  await expect(page.locator('#comment-login a')).toHaveAttribute('href', `/fr/login?next=%2Ffr%2Fp%2F${published}`);
  await expect(page.locator('#session a')).toHaveText('Se connecter');

  // Fermer le panneau revient à la carte.
  await page.locator('#post-close').click();
  await expect(panel).toBeHidden();
  await expect(page).toHaveURL(/\/fr\/$/);
  await page.goBack();
  await expect(panel).toBeVisible();
});

test('la photo et la vidéo s’ouvrent dans la visionneuse', async ({ page }) => {
  const { published } = seed();
  await page.goto(`/fr/p/${published}`);
  await page.locator('#post-gallery button').first().click();
  await expect(page.locator('#lightbox-img')).toBeVisible();
  await expect(page.locator('#lightbox-caption')).toHaveText('Le boulevard des Pyrénées');
  await page.keyboard.press('Escape');
  await expect(page.locator('#lightbox')).toBeHidden();

  await page.locator('#post-gallery button.video').click();
  const video = page.locator('#lightbox-video');
  await expect(video).toBeVisible();
  // La vidéo est réellement servie et décodable (requêtes partielles comprises).
  await expect.poll(() => video.evaluate((v) => v.readyState)).toBeGreaterThanOrEqual(1);
  expect(await video.evaluate((v) => Math.round(v.duration))).toBe(2);
  await page.locator('#lightbox-close').click();
  await expect(page.locator('#lightbox')).toBeHidden();
  expect(await video.evaluate((v) => v.paused)).toBe(true);
});

test('les fichiers vidéo acceptent les requêtes partielles', async ({ request }) => {
  const { published } = seed();
  const post = await (await request.get(`/api/public/posts/${published}`)).json();
  const url = post.photos.find((p) => p.kind === 'video').video_url;
  const res = await request.get(url, { headers: { Range: 'bytes=0-99' } });
  expect(res.status()).toBe(206);
  expect((await res.body()).length).toBe(100);
});

test('le site existe en anglais', async ({ page }) => {
  const { published } = seed();
  await page.goto(`/en/p/${published}`);
  await expect(page.locator('#post-meta')).toContainText('by Johan');
  await expect(page.locator('#comments-title')).toHaveText(/^Comments/);
  await expect(page.locator('#session a')).toHaveText('Sign in');
  await expect(page.locator('.lang')).toHaveText('Français');
});

test('la page d’accueil choisit la langue du navigateur', async ({ browser, baseURL }) => {
  const ctx = await browser.newContext({ locale: 'en-GB', baseURL });
  const page = await ctx.newPage();
  await offlineMap(page);
  await page.goto('/');
  await expect(page).toHaveURL(/\/en\/$/);
  await ctx.close();
});
