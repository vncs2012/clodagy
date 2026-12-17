// Driven by validate_team_sharing.py with synthetic links to a loopback-only fixture.
"use strict";
const assert = require("node:assert/strict");
const path = require("node:path");
const readline = require("node:readline");
const {chromium} = require("playwright");
const input = readline.createInterface({input:process.stdin})[Symbol.asyncIterator]();
const out = process.env.TEST_OUT;
const failures = [];

async function open(browser, url, width) {
  const {origin, hostname, hash} = new URL(url);
  assert.equal(hostname, "127.0.0.1");
  const page = await browser.newPage({viewport:{width,height:844}, locale:"pt-BR", colorScheme:"dark"});
  page.setDefaultTimeout(8500);
  page.on("pageerror", err => failures.push(err.name));
  page.on("request", req => {
    const requested = new URL(req.url());
    if (requested.origin !== origin || req.url().includes(hash.slice(1)) || requested.pathname === "/api") {
      failures.push("unexpected request");
    }
  });
  await page.goto(url);
  await page.locator("#room").waitFor();
  assert.equal(new URL(page.url()).hash, "");
  assert.ok(await page.evaluate(() => !sessionStorage.length && !localStorage.length));
  assert.equal(await page.innerText("#status"), "Concluída");
  assert.match(await page.innerText("#steps"), /Orquestração pela skill/);
  assert.match(await page.innerText("#messages"), /Podemos revisar/);
  return page;
}

async function capture(page, name, width) {
  await page.setViewportSize({width, height:width === 320 ? 640 : 844});
  await page.waitForFunction(w => innerWidth === w, width);
  assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  if (out) await page.screenshot({path:path.join(out, name + ".png"), fullPage:true});
}

async function run(browser) {
  const reader = await open(browser, process.env.TEST_READER, 390);
  const writer = await open(browser, process.env.TEST_WRITER, 1100);
  assert.equal(await reader.innerText("#permission"), "Somente leitura");
  assert.ok(!await reader.isVisible("#composer"));
  assert.equal(await writer.innerText("#permission"), "Pode comentar");
  await writer.fill("#text", "Conferi os critérios. Falta validar o caso de cadastro incompleto.");
  await writer.click("#send");
  await reader.getByText(/Falta validar/).waitFor();
  await capture(reader, "leitura", 390);
  await capture(writer, "convidado", 1100);
  console.log("commented");
  assert.equal((await input.next()).value, "changed");
  await reader.locator("#composer").waitFor();
  await writer.locator("#composer").waitFor({state:"hidden"});
  await reader.fill("#text", "Pode deixar, vou conferir a mensagem <aviso>.");
  await reader.press("#text", "Control+Enter");
  await writer.getByText(/<aviso>/).waitFor();
  assert.equal(await writer.locator("aviso").count(), 0);
  await capture(reader, "celular", 390);
  await reader.emulateMedia({colorScheme:"light"});
  await capture(reader, "compacto-claro", 320);
  console.log("permissions");
  assert.equal((await input.next()).value, "revoked");
  await reader.getByText(/Convite encerrado/).waitFor();
  assert.ok(!await reader.isVisible("#room"));
  assert.equal(await reader.locator("article").count(), 0);
  assert.ok(await writer.isVisible("#room"));
  assert.deepEqual(failures, []);
  console.log("revoked");
}

(async () => {
  const browser = await chromium.launch({args:["--disable-background-networking","--disable-component-update"]});
  try { await run(browser); } finally { await browser.close(); process.stdin.destroy(); }
})().catch(e => {
  console.error(String(e.stack).replace(/[a-f0-9]{32}/g, "…"));
  process.exitCode = 1;
});
