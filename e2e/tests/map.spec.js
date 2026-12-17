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

test('les statistiques du voyage', async ({ page, request }) => {
  const stats = await (await request.get('/api/public/stats')).json();
  expect(stats.departements.list.filter((d) => d.status === 'slept').map((d) => d.code).sort())
    .toEqual(['40', '64']);
  expect([stats.posts, stats.photos, stats.videos]).toEqual([1, 1, 1]);

  await page.goto('/fr/');
  await page.locator('#open-stats').click();
  const panel = page.locator('#stats-panel');
  await expect(panel).toBeVisible();
  await expect(page.locator('#stats-title')).toHaveText('Le voyage en chiffres');
  await expect(page.locator('#big-stats')).toContainText(`${stats.departements.crossed} sur 96`);
  await expect(page.locator('#big-stats')).toContainText('départements où nous avons dormi');

  // Une barre par jour ; un clic montre le trajet de ce jour-là.
  const bars = page.locator('#chart rect');
  await expect(bars).toHaveCount(stats.daily.length);
  const longest = stats.records.longest_day;
  await page.locator(`#chart rect[data-date="${longest.date}"]`).click();
  await expect(page.locator('#day-chip')).toBeVisible();
  await expect(page.locator('#day-chip-text')).toContainText(`${Math.round(longest.km)} km`);
  await page.locator('#day-chip-close').click();
  await expect(page.locator('#day-chip')).toBeHidden();

  // Records : le plus long séjour, à Biarritz (une nuit, comme Mont-de-Marsan).
  const stay = page.locator('.record', { hasText: 'Le plus long séjour' });
  await expect(stay).toContainText('1 nuit · Pyrénées-Atlantiques');
  await stay.click();
  await expect(page.locator('.maplibregl-popup', { hasText: 'Le plus long séjour' })).toBeVisible();

  // Échap ferme le panneau ; ouvrir un post le ferme aussi.
  await page.keyboard.press('Escape');
  await expect(panel).toBeHidden();
  await page.locator('#open-stats').click();
  await expect(panel).toBeVisible();
  await page.goto(`/fr/p/${seed().published}`);
  await expect(page.locator('#post')).toBeVisible();
  await expect(panel).toBeHidden();
});

test('couleurs du tracé, tentes et navigation entre les jours', async ({ page, request }) => {
  const track = await (await request.get('/api/public/track')).json();
  const pieces = track.features.filter((f) => f.properties.kind === 'day');
  // En voiture d'une ville à l'autre (2 min entre deux positions : pas de trou).
  expect(pieces.length).toBeGreaterThan(0);
  expect(pieces.every((f) => f.geometry.type === 'LineString')).toBe(true);
  expect(pieces.filter((f) => !f.properties.gap).map((f) => f.properties.mode)).toContain('vehicle');
  const stats = await (await request.get('/api/public/stats')).json();
  expect(stats.nights.map((n) => n.nights)).toEqual([1, 1]);

  await page.goto('/fr/');
  const legend = page.locator('#legend');
  await expect(legend).toBeVisible();
  await expect(legend).toContainText('voiture, bus, train');

  // Une tente par nuit, avec la date.
  const tents = page.locator('.tent-marker');
  await expect(tents).toHaveCount(2);
  await expect(tents.first()).toBeVisible();
  await tents.first().click();
  await expect(page.locator('.maplibregl-popup', { hasText: 'Nuit du' })).toBeVisible();

  // D'un jour à l'autre avec les flèches.
  const dates = stats.daily.filter((d) => d.km > 0).map((d) => d.date);
  await page.locator('#open-stats').click();
  await page.locator(`#chart rect[data-date="${dates[0]}"]`).click();
  const chip = page.locator('#day-chip-text');
  await expect(chip).toContainText(`${Math.round(stats.daily.find((d) => d.date === dates[0]).km)} km`);
  await expect(page.locator('#day-prev')).toBeDisabled();
  await page.locator('#day-next').click();
  await expect(chip).toContainText(`${Math.round(stats.daily.find((d) => d.date === dates[1]).km)} km`);
  // La barre du jour choisi est foncée dans le graphique.
  await expect(page.locator('#chart rect.chosen')).toHaveAttribute('data-date', dates[1]);
  await page.locator('#day-prev').click();
  await expect(chip).toContainText(`${Math.round(stats.daily.find((d) => d.date === dates[0]).km)} km`);
});

test('la carte des départements', async ({ page }) => {
  await page.goto('/fr/');
  const deps = page.waitForResponse(/departements\.geojson/);
  await page.locator('#view-deps').click();
  expect((await deps).ok()).toBeTruthy();
  await expect(page.locator('#view-deps')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('#legend-deps')).toBeVisible();
  await expect(page.locator('#legend')).toBeHidden();

  // Depuis la liste du panneau : la fiche du département s'ouvre sur la carte.
  await page.locator('#open-stats').click();
  await page.locator('.deps-group button', { hasText: 'Landes' }).click();
  const popup = page.locator('.dep-popup');
  await expect(popup).toContainText('Landes (40)');
  await expect(popup).toContainText('Nous y avons dormi 1 nuit');

  await page.locator('#view-route').click();
  await expect(page.locator('#legend-deps')).toBeHidden();
  await expect(page.locator('.dep-popup')).toHaveCount(0);
});

test('les statistiques en anglais, sur téléphone', async ({ browser, baseURL }) => {
  const { devices } = require('@playwright/test');
  const ctx = await browser.newContext({ ...devices['Pixel 7'], baseURL });
  const page = await ctx.newPage();
  await offlineMap(page);
  await page.goto('/en/');
  await page.locator('#open-stats').click();
  await expect(page.locator('#stats-title')).toHaveText('The trip in numbers');
  await expect(page.locator('#big-stats')).toContainText('départements we slept in');
  // Sur téléphone, choisir un jour ferme le panneau pour montrer la carte.
  await page.locator('#chart rect').first().click();
  await expect(page.locator('#stats-panel')).toBeHidden();
  await expect(page.locator('#day-chip')).toBeVisible();
  await ctx.close();
});

test('un lien ouvre directement la carte des départements', async ({ page }) => {
  await page.goto('/fr/#departements');
  await expect(page.locator('#view-deps')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('#legend-deps')).toBeVisible();
});
