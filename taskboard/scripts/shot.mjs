// 用本机 Chrome 截图：node scripts/shot.mjs <url> <out.png> [dark|light] [width] [height]
import { chromium } from 'playwright-core';
const [url, out, scheme = 'dark', w = '1440', h = '900'] = process.argv.slice(2);
const browser = await chromium.launch({ channel: 'chrome', headless: true });
const page = await browser.newPage({ viewport: { width: +w, height: +h }, colorScheme: scheme, deviceScaleFactor: 1 });
await page.goto(url, { waitUntil: 'networkidle' });
await page.waitForTimeout(600);
await page.screenshot({ path: out });
await browser.close();
console.log('saved', out);
