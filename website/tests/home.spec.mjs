import { expect, test } from '@playwright/test';

test('preview and campaign links identify the official homepage', async ({ page }) => {
  await page.goto(`${process.env.BASE_PATH || '/'}?ref=preview#architecture`);
  await expect(page.locator('head link[rel="canonical"]')).toHaveAttribute('href', 'https://moltharness.dev/');
});

test('tab and home screen icons decode under the site base path', async ({ page }) => {
  const base = process.env.BASE_PATH || '/';
  await page.goto(base);
  for (const region of ['header', 'footer']) {
    const logo = page.locator(region).getByRole('link', { name: 'Molt home' }).locator('img');
    await expect(logo).toHaveAttribute('src', `${base}molt.png`);
    await logo.evaluate(img => img.decode());
    await expect(logo).toBeVisible();
  }
  for (const [name, size] of [['favicon.ico', 48], ['favicon-16.png', 16], ['favicon-32.png', 32], ['apple-touch-icon.png', 180]]) {
    const rel = size === 180 ? 'apple-touch-icon' : 'icon';
    const [stem, extension] = name.split('.');
    const link = page.locator(`head link[rel="${rel}"][sizes~="${size}x${size}"][href$=".${extension}"]`);
    const href = await link.getAttribute('href');
    expect(href).toMatch(new RegExp(`^${base}_astro/${stem}[.][\\w-]+[.]${extension}$`));
    // Clients that discover icons at the conventional URLs get the same artwork.
    const [linked, fallback] = await Promise.all([page.request.get(href), page.request.get(`${base}${name}`)]);
    expect(fallback.ok()).toBe(true);
    expect(await linked.body()).toEqual(await fallback.body());
    const dimensions = await link.evaluate(async el => {
      const icon = new Image();
      icon.src = el.href;
      await icon.decode();
      return [icon.naturalWidth, icon.naturalHeight];
    });
    expect(dimensions).toEqual([size, size]);
  }
});

test('Pip waves once on arrival unless the visitor prefers reduced motion', async ({ page }) => {
  const base = process.env.BASE_PATH || '/';
  for (const [reducedMotion, name] of [['reduce', 'coast'], ['no-preference', 'coast-wave']]) {
    await page.emulateMedia({ reducedMotion });
    await page.goto(base);
    const hero = page.locator('.hero .coast');
    await hero.evaluate(img => img.decode());
    const src = await hero.evaluate(img => img.currentSrc);
    expect(new URL(src).pathname.slice(base.length)).toMatch(new RegExp(`^_astro/${name}[.][\\w-]+[.]png$`));
    const png = await (await page.request.get(src)).body();
    const control = png.indexOf('acTL'); // APNG frame count and play count
    if (reducedMotion === 'reduce') {
      expect(control).toBe(-1);
    } else {
      expect(control).toBeGreaterThan(0);
      expect(png.readUInt32BE(control + 4)).toBeGreaterThan(1);
      expect(png.readUInt32BE(control + 8)).toBe(1);
    }
  }
});

test('the skipper scene has a versioned URL and loads at the bottom of the page', async ({ page }) => {
  const base = process.env.BASE_PATH || '/';
  await page.goto(base);
  const harbor = page.locator('img.harbor');
  await harbor.scrollIntoViewIfNeeded();
  await harbor.evaluate(img => img.decode());
  const src = await harbor.evaluate(img => img.currentSrc);
  expect(new URL(src).pathname.slice(base.length)).toMatch(/^_astro\/harbor-coast\.[\w-]+\.png$/);
});

for (const [width, height] of [[320, 568], [390, 844], [1440, 900]]) {
  test(`navigation and layout at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto('/');
    await page.getByRole('link', { name: 'Try the demo' }).click();
    await expect(page.getByRole('button', { name: 'Run once' })).toBeInViewport({ ratio: 1 });
    await expect(page.locator('.views [aria-pressed=true]')).toHaveText(width < 600 ? 'Review' : 'Overview');
    for (const button of await page.locator('.views button, .loop button').all()) {
      await button.click();
      await expect(button).toHaveAttribute('aria-pressed', 'true');
      await expect(page.locator('#' + await button.getAttribute('aria-controls'))).toBeVisible();
    }
    for (const el of [page.locator('body'), ...await page.locator('.install pre').all()]) {
      expect(await el.evaluate(node => node.scrollWidth <= node.clientWidth)).toBe(true);
    }
  });
}

for (const [name, count] of [['Explore', 2], ['Context', 1], ['Repeat', 2]]) {
  test(`${name}: fresh reviews, denial and reset`, async ({ page }) => {
    await page.goto('/#demo');
    await page.getByRole('button', { name, exact: true }).click();
    const demo = page.locator('#demo');
    const run = demo.getByRole('button', { name: 'Run once' });
    const reset = demo.getByRole('button', { name: 'Reset' });
    for (let approved = 0; approved <= count; approved++) {
      await expect(demo.locator('.output:visible')).toHaveCount(0);
      for (let i = 0; i < approved; i++) {
        await expect(demo.getByRole('status')).toHaveText(`Review ${i + 1} of ${count}`);
        await run.click();
      }
      if (approved < count) {
        await demo.getByRole('button', { name: 'Deny' }).click();
        await expect(demo.locator('.answer:visible')).toHaveCount(0);
        await expect(demo.getByRole('status')).toContainText('Denied');
      } else {
        await expect(demo.locator('.answer:visible')).toHaveCount(1);
        if (name === 'Context') await expect(page.locator('.compare')).toBeVisible();
      }
      await expect(run).toBeHidden();
      await expect(demo.locator('.output:visible')).toHaveCount(approved);
      await reset.click();
    }
  });
}

for (const width of [375, 1440]) {
  test(`gallery keeps the full frame at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height: 900 });
    await page.goto('/#desktop');
    const sources = new Set();
    for (const button of await page.locator('.views button').all()) {
      await button.click();
      const view = page.locator('#desktop figure:visible');
      const image = await view.locator('img').evaluate(async img => {
        await img.decode();
        const rect = img.getBoundingClientRect();
        return { src: img.getAttribute('src'), w: img.naturalWidth, h: img.naturalHeight,
          width: rect.width, height: rect.height, frame: img.parentElement.clientWidth };
      });
      expect(image.width).toBeCloseTo(image.frame, 0);
      expect(image.height).toBeCloseTo(image.width * image.h / image.w, 0);
      expect(image.w).toBeGreaterThanOrEqual(2 * image.width);
      if (await button.innerText() === 'Overview') expect(image.w / image.h).toBe(16 / 10);
      for (const link of await view.getByRole('link').all()) {
        await expect(link).toHaveAttribute('href', image.src);
      }
      sources.add(image.src);
    }
    expect(sources.size).toBe(4);
  });
}

for (const [width, height] of [[320, 568], [1440, 900]]) {
  test(`context edit only trims earlier model logs at ${width}px`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto('/#architecture');
    await page.getByRole('button', { name: 'Model', exact: true }).click();
    await page.getByRole('link', { name: 'Try a context edit' }).click();
    await expect(page.locator('#context')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('.bar')).toBeInViewport({ ratio: 1 });
    await expect(page.locator('#run')).toBeInViewport({ ratio: 1 });
    const chat = page.locator('.column').first();
    const model = page.locator('.working');
    const original = await chat.locator('li').allTextContents();
    expect(original).toHaveLength(6);
    async function checkViews(edited) {
      await expect(chat.locator('.count')).toHaveText('12 entries');
      await expect(chat.locator('li:visible')).toHaveText(original);
      await expect(model.locator('.count')).toHaveText(edited ? '4 entries' : '12 entries', { useInnerText: true });
      await expect(model.locator('li:visible')).toHaveText(edited ? original.filter(text => !text.includes('logs')) : original);
    }
    await checkViews(false);
    await page.locator('#deny').click();
    await checkViews(false);
    await expect(page.locator('.snapshots')).toBeHidden();
    await page.locator('#reset').click();
    await page.locator('#run').click();
    await checkViews(true);
    await expect(page.locator('.columns')).toBeInViewport({ ratio: 1 });
    await page.getByRole('button', { name: 'Before' }).click();
    await checkViews(false);
    await page.getByRole('button', { name: 'After' }).click();
    await checkViews(true);
    await expect(page.locator('.output:visible')).toHaveCount(1);
    await page.locator('#reset').click();
    await checkViews(false);
  });
}

test('Harbor walkthrough reuses the approved commands and outputs in the earlier chat', async ({ page }) => {
  await page.goto('/#demo');
  const entries = [];
  for (const chapter of ['Explore', 'Repeat']) {
    await expect(page.locator('.scenarios [aria-pressed=true]')).toHaveText(chapter);
    const session = page.locator('.session:visible');
    await expect(session.locator('.output:visible')).toHaveCount(0);
    for (let i = 0; i < 2; i++) {
      const command = session.locator('.command').nth(i);
      await expect(command).toContainText('/Projects/harbor · /bin/bash · 60 s');
      if (chapter === 'Repeat') await expect(command.locator('pre')).toHaveText('cargo test stops_at_limit');
      await page.locator('#run').click();
      entries.push(await command.locator('pre').textContent(), await session.locator('.output').nth(i).textContent());
    }
    await page.locator('#next').click();
  }
  await expect(page).toHaveURL(/#context$/);
  await page.locator('.compare summary').click();
  const history = await page.locator('.compare pre').allTextContents();
  expect(history).toHaveLength(12);
  expect([...history.slice(1, 5), ...history.slice(7, 11)]).toEqual(entries);
  await page.reload();
  await expect(page.locator('#context')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('#run')).toBeVisible();
  await expect(page.locator('.snapshots')).toBeHidden();
});

test('a direct context link lands on the review with motion enabled', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'no-preference' });
  await page.goto('/#context');
  await expect(page.locator('#context')).toHaveAttribute('aria-pressed', 'true');
  await expect(page.locator('.bar')).toBeInViewport({ ratio: 1 });
  await expect(page.locator('#run')).toBeInViewport({ ratio: 1 });
  await page.locator('#run').click();
  await expect(page.locator('.working li:visible')).toHaveCount(4);
  await page.getByRole('button', { name: 'Before' }).click();
  await expect(page.locator('.working li:visible')).toHaveCount(6);
});

test('desktop walkthrough is opt-in, captioned and returns to the selected screenshot', async ({ page }) => {
  const requests = [];
  page.on('request', req => { if (/\.(webm|mp4)$/.test(req.url())) requests.push(req.url()); });
  await page.goto('/#walkthrough');
  const tour = page.locator('#walkthrough');
  await tour.getByText('Transcript').click();
  await expect(tour.locator('li')).toHaveCount(11);
  await expect(tour).toContainText('Nothing is sent to the model.');
  await page.locator('.views').getByText('Git diff').click();
  expect(requests).toEqual([]);
  await tour.getByRole('button').click();
  const player = page.locator('#film video');
  await expect(player).toBeVisible();
  await expect.poll(() => player.evaluate(v => v.currentTime)).toBeGreaterThan(0);
  expect(requests.length).toBeGreaterThan(0);
  expect(await player.evaluate(v => [v.duration, v.videoWidth, v.videoHeight])).toEqual([40, 1600, 1000]);
  await expect.poll(() => player.evaluate(v => v.textTracks[0].cues?.length)).toBe(11);
  await expect(page.locator('.caption')).toBeVisible();
  await player.evaluate(v => v.currentTime = 34);
  await expect.poll(() => player.evaluate(v => v.textTracks[0].activeCues[0]?.text)).toContain('Preview the next request');
  await expect(page.locator('.caption')).toContainText('Preview the next request');
  await player.evaluate(v => v.requestFullscreen());
  await expect.poll(() => player.evaluate(v => v.textTracks[0].mode)).toBe('showing');
  await page.evaluate(() => document.exitFullscreen());
  await expect(page.locator('.caption')).toBeVisible();
  await tour.getByRole('button').click();
  await expect(player).toBeHidden();
  expect(await player.evaluate(v => v.paused)).toBe(true);
  await expect(page.locator('#shot-3')).toBeVisible();
});

test('first run: prerequisites and exact clipboard text on a narrow phone', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  await page.setViewportSize({ width: 320, height: 568 });
  await page.goto('/#quick-start');
  for (const [os, dependency] of [['Windows', 'MSVC'], ['Linux', 'Wayland'], ['macOS', 'Xcode']]) {
    await page.locator('.platforms').getByText(os).click();
    await expect(page.locator('[id^=platform-]:visible')).toContainText(dependency);
    expect(await page.evaluate(() => document.body.scrollWidth)).toBe(320);
  }
  const commands = ['git clone https://github.com/bluepe4u/Molt.git', 'cd Molt', 'cargo run --release --locked'];
  const buttons = page.locator('.install button');
  await expect(buttons).toHaveCount(4);
  for (const [index, text] of [commands.join('\n'), ...commands].entries()) {
    await buttons.nth(index).click();
    await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(text);
  }
});

test('inline captions are legible below the controls and follow seeking on phones', async ({ page }) => {
  await page.setViewportSize({ width: 320, height: 568 });
  await page.goto('/#walkthrough');
  await page.locator('#walkthrough button').click();
  const video = page.locator('#film video');
  const captions = page.locator('#film .caption');
  // WebKit rounds fractional intersections against the rounded player frame.
  await expect(captions).toBeInViewport({ ratio: 0.99 });
  const bounds = await captions.boundingBox();
  const frame = await video.boundingBox();
  expect(bounds.y).toBeGreaterThanOrEqual(frame.y + frame.height - 1);
  expect(bounds.y + bounds.height).toBeLessThanOrEqual(page.viewportSize().height);
  expect(await captions.evaluate(el => parseFloat(getComputedStyle(el).fontSize))).toBeGreaterThanOrEqual(18);
  await expect.poll(() => video.evaluate(v => v.textTracks[0].cues?.length)).toBe(11);
  const cues = await video.evaluate(v => {
    v.pause();
    return Array.from(v.textTracks[0].cues, cue => ({ at: cue.startTime + 0.2, text: cue.text }));
  });
  for (const cue of cues.reverse()) {
    await video.evaluate((v, at) => v.currentTime = at, cue.at);
    await expect(captions).toHaveText(cue.text);
    expect(await captions.evaluate(c => c.scrollWidth <= c.clientWidth && c.scrollHeight <= c.clientHeight)).toBe(true);
  }
});

test('provider guide: keyboard selection shows one setup path and never connects', async ({ page, baseURL }) => {
  const external = [];
  page.on('request', req => { if (new URL(req.url()).origin !== new URL(baseURL).origin) external.push(req.url()); });
  await page.setViewportSize({ width: 320, height: 568 });
  await page.goto('/#providers');
  const panel = page.locator('[id^=route-]:visible');
  for (const [label, content, target] of [
    ['Subscription', 'Continue with ChatGPT', '#connect-a-model'],
    ['Local model', '127.0.0.1:11434', '#connect-a-model'],
    ['API key', 'OS credential store', 'direct-api.md#set-up-a-model'],
    ['Gateway', 'never sends saved keys', 'api-gateways.md#configure-a-model'],
  ]) {
    const choice = page.locator('.routes').getByRole('button', { name: label });
    await choice.press('Enter');
    await expect(choice).toHaveAttribute('aria-pressed', 'true');
    await expect(panel).toHaveCount(1);
    await expect(panel).toContainText(content);
    expect(await panel.getByRole('link').getAttribute('href')).toContain(target);
    expect(await page.evaluate(() => document.body.scrollWidth)).toBe(320);
  }
  expect(external).toEqual([]);
});

test('provider setup and the walkthrough transcript work without JavaScript', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ javaScriptEnabled: false, baseURL });
  await page.goto('/#providers');
  await expect(page.locator('[id^=route-]:visible')).toHaveCount(4);
  await page.locator('#walkthrough summary').click();
  await expect(page.locator('#walkthrough li:visible')).toHaveCount(11);
  await page.close();
});

test('all architecture icons are embedded and decode on a phone', async ({ page }) => {
  await page.setViewportSize({ width: 440, height: 956 });
  await page.goto('/#architecture');
  const buttons = page.locator('.loop button');
  await expect(buttons).toHaveCount(4);
  for (const button of await buttons.all()) {
    const icon = button.locator('img');
    await expect(icon).toHaveAttribute('src', /^data:image\/png;base64,/);
    await icon.evaluate(img => img.decode());
    await button.click();
    const link = page.locator('.details a:visible');
    expect(await link.evaluate(el => el.offsetHeight < 2 * parseFloat(getComputedStyle(el).lineHeight))).toBe(true);
  }
});


test('inline captions follow the video when native subtitles are unavailable', async ({ page }) => {
  await page.setViewportSize({ width: 440, height: 956 });
  // Reproduce a static host without byte-range support.
  await page.route(/\.(mp4|webm)$/, async route => {
    const response = await route.fetch({ headers: { range: undefined } });
    await route.fulfill({ status: 200, body: await response.body(), contentType: response.headers()['content-type'] });
  });
  await page.route('**/*.vtt*', route => route.abort());
  await page.goto('/#walkthrough');
  await page.locator('#walkthrough button').click();
  const video = page.locator('#film video');
  await expect.poll(() => video.evaluate(v => v.currentTime)).toBeGreaterThan(0);
  await video.evaluate(v => {
    v.pause();
    v.textTracks[0].mode = 'disabled';
  });
  const caption = page.locator('#film .caption');
  const transcript = page.locator('#walkthrough li');
  for (const row of await transcript.all()) {
    const at = Number(await row.getAttribute('data-start')) + 0.3;
    await video.evaluate((v, t) => v.currentTime = t, at);
    await expect(caption).toBeVisible();
    await expect(caption).toHaveText(await row.locator('span').last().textContent());
  }
});
