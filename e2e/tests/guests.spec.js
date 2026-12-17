// Parcours d'un proche invité, du lien d'invitation à la suppression de
// son compte. Les étapes se suivent et partagent le même navigateur.
const { test, expect } = require('@playwright/test');
const { authorApi, seed, offlineMap, collectErrors, PASSWORD } = require('./helpers');

test.describe.configure({ mode: 'serial' });

const MAMIE_PW = 'les crêpes de mamie';
let context;
let page;
let author;
let errors;
let mamieId;

test.beforeAll(async ({ browser, baseURL }) => {
  context = await browser.newContext({ baseURL, locale: 'fr-FR' });
  await offlineMap(context);
  page = await context.newPage();
  errors = collectErrors(page);
  // Les confirmations (supprimer...) sont acceptées.
  page.on('dialog', (d) => d.accept());
  author = await authorApi(baseURL);
});

test.afterAll(async () => {
  await context.close();
  await author.dispose();
});

test.afterEach(() => {
  expect(errors, 'erreurs JavaScript').toEqual([]);
});

test('un lien inconnu est refusé', async () => {
  await page.goto('/fr/join#vv_faux');
  await expect(page.locator('#join-invalid h1')).toHaveText("Ce lien n'est plus valable");
  await page.goto('/fr/join');
  await expect(page.locator('#join-invalid')).toBeVisible();
});

test('une invitation crée un compte', async () => {
  const inv = await author.post('/api/v1/invitations', { note: 'Mamie' });
  expect(inv.url).toMatch(/\/join#vv_[0-9a-f]{64}$/);
  // Le lien envoyé est /join#... : il redirige vers la langue du navigateur
  // en gardant le jeton.
  await page.goto(inv.url.replace(/^https?:\/\/[^/]+/, ''));
  await expect(page).toHaveURL(/\/fr\/join#vv_/);
  await expect(page.locator('#join-invite h1')).toHaveText('Bienvenue !');

  const form = page.locator('#invite-form');
  await form.locator('input[name=display_name]').fill('Mamie Jo');
  // Identifiant proposé à partir du nom, sans accents ni espaces.
  await expect(form.locator('input[name=username]')).toHaveValue('mamie.jo');
  await form.locator('input[name=username]').fill('mamie');

  await form.locator('input[name=password]').fill('court');
  await form.locator('input[name=confirm]').fill('court');
  await form.locator('button[type=submit]').click();
  await expect(form.locator('.form-error')).toHaveText('Le mot de passe doit faire au moins 10 caractères.');

  await form.locator('input[name=password]').fill(MAMIE_PW);
  await form.locator('input[name=confirm]').fill('les crepes de mamie');
  await form.locator('button[type=submit]').click();
  await expect(form.locator('.form-error')).toHaveText('Les deux mots de passe ne sont pas identiques.');
  await expect(form.locator('input[name=confirm]')).toBeFocused();

  await form.locator('.show-pw').check();
  await expect(form.locator('input[name=confirm]')).toHaveAttribute('type', 'text');
  await form.locator('input[name=confirm]').fill(MAMIE_PW);
  await form.locator('button[type=submit]').click();

  await expect(page).toHaveURL(/\/fr\/$/);
  await expect(page.locator('#session')).toContainText('Bonjour Mamie Jo');
  await expect(page.locator('#session')).toContainText('Nous écrire');

  // Le lien ne sert qu'une fois.
  await page.goto(inv.url.replace(/^https?:\/\/[^/]+/, ''));
  await expect(page.locator('#join-invalid')).toBeVisible();

  const visitors = (await author.get('/api/v1/visitors')).visitors;
  const mamie = visitors.find((v) => v.username === 'mamie');
  expect(mamie.invited_as).toBe('Mamie');
  mamieId = mamie.id;
});

test('commenter un post, voir la réponse, supprimer son commentaire', async () => {
  const { published } = seed();
  await page.goto(`/fr/p/${published}`);
  const form = page.locator('#comment-form');
  await expect(form).toBeVisible();
  await form.locator('button[type=submit]').click();
  await expect(form.locator('.form-error')).toHaveText('Le texte est vide.');

  await page.locator('#comment-body').fill('Quelle belle étape !\nOn pense fort à vous.');
  await form.locator('button[type=submit]').click();
  const mine = page.locator('.comment').filter({ hasText: 'Quelle belle étape' });
  await expect(mine).toBeVisible();
  await expect(mine.locator('.comment-body')).toHaveText('Quelle belle étape !\nOn pense fort à vous.');
  await expect(page.locator('#comment-body')).toHaveValue('');
  await expect(page.locator('#comments-title')).toHaveText('Commentaires (1)');

  // Réponse de Johan depuis l'appli.
  await author.post(`/api/v1/posts/${published}/comments`, { body: 'Merci Mamie ❤️' });
  await page.reload();
  const reply = page.locator('.comment.by-author');
  await expect(reply).toContainText('Merci Mamie');
  await expect(reply.locator('.comment-tag')).toHaveText('en route');
  // Un invité ne peut supprimer que ses propres commentaires.
  await expect(reply.locator('.comment-delete')).toHaveCount(0);

  await mine.locator('.comment-delete').click();
  await expect(mine).toHaveCount(0);
  await expect(page.locator('#comments-title')).toHaveText('Commentaires (1)');
});

test('écrire aux voyageurs et lire leur réponse', async () => {
  await page.goto('/fr/messages');
  await expect(page.locator('.thread-empty')).toHaveText(/Pas encore de message/);
  await page.locator('#message-body').fill('Vous passez par Lyon ?');
  await page.locator('#message-form button').click();
  await expect(page.locator('.bubble.mine')).toContainText('Vous passez par Lyon ?');

  const threads = (await author.get('/api/v1/messages/threads')).threads;
  expect(threads[0].unread).toBe(1);
  await author.post(`/api/v1/messages/threads/${threads[0].visitor_id}`, { body: 'Oui, vers le 20 !' });

  // Pastille « 1 » sur la carte, qui disparaît une fois le message lu.
  await page.goto('/fr/');
  await expect(page.locator('#session .badge')).toHaveText('1');
  await page.locator('#session a', { hasText: 'Nous écrire' }).click();
  await expect(page.locator('.bubble:not(.mine)')).toContainText('Johan');
  await expect(page.locator('.bubble:not(.mine)')).toContainText('Oui, vers le 20 !');
  await page.goto('/fr/');
  await expect(page.locator('#session')).toContainText('Nous écrire');
  await expect(page.locator('#session .badge')).toHaveCount(0);
});

test('mon compte : nom et mot de passe', async () => {
  await page.goto('/fr/account');
  await expect(page.locator('#account-summary')).toContainText('Mamie Jo · mamie');
  const profile = page.locator('#profile-form');
  await profile.locator('input[name=display_name]').fill('  Mamie   Josette ');
  await profile.locator('button').click();
  await expect(profile.locator('.form-ok')).toHaveText('Enregistré.');
  await expect(profile.locator('input[name=display_name]')).toHaveValue('Mamie Josette');

  const pw = page.locator('#password-form');
  await pw.locator('input[name=current]').fill('faux mot de passe');
  await pw.locator('input[name=new]').fill('le nouveau de mamie');
  await pw.locator('input[name=confirm]').fill('le nouveau de mamie');
  await pw.locator('button[type=submit]').click();
  await expect(pw.locator('.form-error')).toHaveText('Mot de passe actuel incorrect.');

  await pw.locator('input[name=current]').fill(MAMIE_PW);
  await pw.locator('input[name=confirm]').fill('le nouveau de mamy');
  await pw.locator('button[type=submit]').click();
  await expect(pw.locator('.form-error')).toHaveText('Les deux mots de passe ne sont pas identiques.');

  await pw.locator('input[name=confirm]').fill('le nouveau de mamie');
  await pw.locator('button[type=submit]').click();
  await expect(pw.locator('.form-ok')).toHaveText('Enregistré.');
  await expect(pw.locator('input[name=new]')).toHaveValue('');
  // La session de ce navigateur continue.
  await page.reload();
  await expect(page.locator('#account-summary')).toContainText('Mamie Josette');
});

test('se déconnecter, puis se reconnecter', async () => {
  await page.goto('/fr/account');
  await page.locator('#logout').click();
  await expect(page).toHaveURL(/\/fr\/$/);
  await expect(page.locator('#session a')).toHaveText('Se connecter');

  // Page réservée : renvoi vers la connexion, puis retour.
  await page.goto('/fr/messages');
  await expect(page).toHaveURL(/\/fr\/login\?next=%2Ffr%2Fmessages$/);
  const form = page.locator('#login-form');
  await form.locator('input[name=username]').fill('mamie');
  await form.locator('input[name=password]').fill(MAMIE_PW);
  await form.locator('button').click();
  await expect(form.locator('.form-error')).toHaveText('Identifiant ou mot de passe incorrect.');
  await form.locator('input[name=username]').fill('MAMIE');
  await form.locator('input[name=password]').fill('le nouveau de mamie');
  await form.locator('button').click();
  await expect(page).toHaveURL(/\/fr\/messages$/);
  await expect(page.locator('.bubble')).toHaveCount(2);
});

test('mot de passe oublié : lien envoyé par les voyageurs', async ({ browser, baseURL }) => {
  const link = await author.post(`/api/v1/visitors/${mamieId}/reset-link`);
  // Ouvert sur un autre appareil (son téléphone).
  const other = await browser.newContext({ baseURL, locale: 'fr-FR' });
  await offlineMap(other);
  const phone = await other.newPage();
  await phone.goto(link.url.replace(/^https?:\/\/[^/]+/, ''));
  await expect(phone.locator('#join-reset h1')).toHaveText('Nouveau mot de passe');
  await expect(phone.locator('#reset-username')).toHaveText('mamie');
  const form = phone.locator('#reset-form');
  await form.locator('input[name=password]').fill('encore un autre mot');
  await form.locator('input[name=confirm]').fill('encore un autre mit');
  await form.locator('button').click();
  await expect(form.locator('.form-error')).toHaveText('Les deux mots de passe ne sont pas identiques.');
  await form.locator('input[name=confirm]').fill('encore un autre mot');
  await form.locator('button').click();
  await expect(phone).toHaveURL(/\/fr\/$/);
  await expect(phone.locator('#session')).toContainText('Bonjour Mamie Josette');
  await other.close();

  // Les autres sessions sont fermées.
  await page.goto('/fr/');
  await expect(page.locator('#session a')).toHaveText('Se connecter');
  const login = await page.request.post('/api/v1/web/login', {
    data: { username: 'mamie', password: 'encore un autre mot' },
    headers: { Origin: baseURL },
  });
  expect(login.status()).toBe(200);
});

test('un compte bloqué perd l’accès et ses commentaires sont masqués', async () => {
  const { published } = seed();
  await page.goto(`/fr/p/${published}`);
  await page.locator('#comment-body').fill('Bisous de Mamie');
  await page.locator('#comment-form button[type=submit]').click();
  await expect(page.locator('.comment', { hasText: 'Bisous de Mamie' })).toBeVisible();

  await author.post(`/api/v1/visitors/${mamieId}/block`);
  await page.reload();
  await expect(page.locator('#session a')).toHaveText('Se connecter');
  await expect(page.locator('#post-title')).toHaveText('Arrivés à Pau !');
  await expect(page.locator('.comment', { hasText: 'Bisous de Mamie' })).toHaveCount(0);

  await author.post(`/api/v1/visitors/${mamieId}/unblock`);
  await page.goto('/fr/login');
  await page.locator('input[name=username]').fill('mamie');
  await page.locator('input[name=password]').fill('encore un autre mot');
  await page.locator('#login-form button').click();
  await expect(page).toHaveURL(/\/fr\/$/);
  await page.goto(`/fr/p/${published}`);
  await expect(page.locator('.comment', { hasText: 'Bisous de Mamie' })).toBeVisible();
});

test('supprimer son compte efface ses commentaires et messages', async ({ baseURL }) => {
  const { published } = seed();
  await page.goto('/fr/account');
  const section = page.locator('#delete-section');
  await section.locator('summary').click();
  await section.locator('input[name=password]').fill('pas le bon');
  await section.locator('button').click();
  await expect(section.locator('.form-error')).toHaveText('Mot de passe actuel incorrect.');
  await section.locator('input[name=password]').fill('encore un autre mot');
  await section.locator('button').click();
  await expect(page).toHaveURL(/\/fr\/$/);
  await expect(page.locator('#session a')).toHaveText('Se connecter');

  const comments = (await (await page.request.get(`/api/public/posts/${published}/comments`)).json()).comments;
  expect(comments.map((c) => c.author)).toEqual(['Johan']);
  expect((await author.get('/api/v1/visitors')).visitors).toEqual([]);
  expect((await author.get('/api/v1/messages/threads')).threads).toEqual([]);
  const login = await page.request.post('/api/v1/web/login', {
    data: { username: 'mamie', password: 'encore un autre mot' },
    headers: { Origin: baseURL },
  });
  expect(login.status()).toBe(401);
});

test('les auteurs connectés sur le site sont renvoyés vers l’appli pour les messages', async ({ baseURL }) => {
  const login = await page.request.post('/api/v1/web/login', {
    data: { username: 'lea', password: PASSWORD },
    headers: { Origin: baseURL },
  });
  expect(login.status()).toBe(200);
  await page.goto('/fr/messages');
  await expect(page.locator('.thread-empty')).toContainText("dans l'appli");
  await expect(page.locator('#message-form')).toBeHidden();
  await page.goto('/fr/account');
  await expect(page.locator('#delete-section')).toBeHidden();
});
