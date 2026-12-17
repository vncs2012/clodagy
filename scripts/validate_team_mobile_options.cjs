// Invoked by validate_team_mobile_options.py against a disposable desktop.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");
const {chromium} = require("playwright");

const link = new URL(process.env.CLODAGY_TEST_URL);
const spec = JSON.parse(process.env.CLODAGY_TEST_SPEC);
const out = process.env.CLODAGY_TEST_OUT;
const home = process.env.CLODAGY_TEST_HOME;
const api = link.origin + "/api";
const key = link.hash.slice(1);
assert.equal(link.protocol, "http:");
assert.equal(link.hostname, "127.0.0.1");
assert.match(key, /^[a-f0-9]{32}$/);

async function until(label, check) {
  const end = Date.now() + 14000;
  while (Date.now() < end) {
    const result = await check();
    if (result) return result;
    await delay(150);
  }
  assert.fail("Tempo esgotado: " + label);
}

async function validate(page) {
  const dialog = page.locator("#teamDecisionDialog");
  const actions = page.locator("#teamDecisions");
  const writes = [];
  const pageErrors = [];
  page.on("pageerror", error => pageErrors.push(error.message));
  page.on("request", request => {
    if (new URL(request.url()).origin !== link.origin || request.url().includes(key)) {
      pageErrors.push("Requisição externa ou chave visível na URL.");
    }
    if (request.url() === api && request.postDataJSON().op !== "snapshot") writes.push(request.postDataJSON());
  });

  async function post(data, status = 200) {
    const response = await page.request.post(api, {
      data, headers:{origin:link.origin, authorization:"Bearer " + key}, timeout:5500,
    });
    try {
      const body = await response.json();
      assert.equal(response.status(), status, JSON.stringify(body));
      assert.equal(response.headers()["cache-control"], "no-store");
      if (status !== 200) assert.ok(body.error, body);
      return body;
    } finally {
      await response.dispose();
    }
  }

  async function reject(data) {
    // Direct API writes share the same rate limit as browser submissions.
    await delay(300);
    await post(data, 409);
    await delay(300);
  }

  async function snapshot() {
    const state = await post({op:"snapshot", teams:true, team:spec.team});
    assert.equal(state.teamControl, true);
    assert.equal(state.team.id, spec.team);
    return state.team;
  }

  function action(kind, check = () => true) {
    return until("ação " + kind, async () => {
      const {actions} = await snapshot();
      const item = actions?.find(item => item.kind === kind && check(item));
      if (!item) return null;
      assert.equal(item.advanced, true);
      assert.match(item.version, /^[a-f0-9]{32}$/);
      assert.deepEqual(item.card, {title:spec.card});
      assert.equal(item.skill ?? null, null);
      return item;
    });
  }

  async function shot(name) {
    const width = page.viewportSize().width;
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth), width);
    if (out) await page.screenshot({path:path.join(out, name + ".png")});
  }

  function request(choice, item) {
    return {op:"team_decide", team:spec.team, version:item.version, choice, reviewVersion:1};
  }

  async function openReview(name) {
    const count = writes.length;
    await actions.getByRole("button", {name, exact:true}).tap();
    await dialog.waitFor();
    assert.equal(writes.length, count, "Revisar não pode enviar uma decisão.");
  }

  async function confirm(name, data) {
    const [response] = await Promise.all([
      page.waitForResponse(res => res.url() === api && res.request().postDataJSON()?.op === "team_decide"),
      dialog.getByRole("button", {name, exact:true}).tap(),
    ]);
    assert.equal(response.status(), 200, await response.text());
    assert.equal((await response.json()).ok, true);
    assert.deepEqual(writes.at(-1), data);
    await dialog.waitFor({state:"hidden"});
  }

  async function checkOptions(advanced) {
    assert.equal(advanced.share, true);
    assert.equal(advanced.summarize, true);
    assert.match(advanced.summaryExecutor, /Codex CLI/);
    for (const name of ["Cartão do quadro", "Compartilhamento de respostas", "Síntese do orquestrador", "Executor da síntese"]) {
      await dialog.getByText(name, {exact:true}).waitFor();
    }
  }

  await page.goto(link.href);
  await page.locator("#mainNav").waitFor();
  assert.equal(page.url(), link.origin + "/");
  await page.locator('[data-page="pending"]').tap();
  await page.locator("#pendingList .line-button").filter({hasText:spec.room}).filter({hasText:"no celular"}).tap();
  await page.locator("#teamHead").getByRole("heading", {name:spec.room, exact:true}).waitFor();
  const original = await action("plan");
  assert.deepEqual(original.steps.map(step => step.role), [spec.triage, spec.research]);
  assert.deepEqual(original.steps[1].dependsOn, [0]);
  assert.equal(original.share, false);
  assert.equal(original.summarize, false);
  await openReview("Revisar plano");
  await dialog.getByText("Cartão do quadro", {exact:true}).waitFor();
  await fs.writeFile(path.join(home, "alterar-opcoes"), "", {flag:"wx"});

  await until("opções verificadas no computador", async () => fs.access(path.join(home, "opcoes-verificadas"))
    .then(() => true, error => {
      if (error.code === "ENOENT") return false;
      throw error;
    }));
  const plan = await action("plan", item => item.version !== original.version && item.share && item.summarize);
  await reject(request("start", original));
  await dialog.getByRole("alert").filter({hasText:"Esta decisão mudou"}).waitFor();
  assert.equal(await dialog.getByRole("button", {name:"Iniciar plano", exact:true}).isVisible(), false);
  await dialog.getByRole("button", {name:"Fechar", exact:true}).tap();
  await openReview("Revisar plano");
  await checkOptions(plan);
  await dialog.getByText("Executor da síntese", {exact:true}).scrollIntoViewIfNeeded();
  await shot("03-plano-com-cartao-compartilhamento-e-sintese");
  await confirm("Iniciar plano", request("start", plan));

  const release = await action("release");
  assert.equal(release.step, 1);
  const waiting = await snapshot();
  assert.deepEqual(waiting.steps.map(step => step.state), ["done", "awaitingApproval"]);
  assert.equal(waiting.board.length, 1);
  assert.equal(waiting.board[0].running, true);
  await reject({op:"team_decide", team:spec.team, version:release.version, choice:"release"});
  await openReview("Revisar liberação · " + spec.research);
  await dialog.getByRole("heading", {name:"Recursos da etapa", exact:true}).waitFor();
  await checkOptions(release);
  await dialog.getByText("Síntese do orquestrador", {exact:true}).scrollIntoViewIfNeeded();
  await shot("04-liberacao-com-opcoes");
  await confirm("Liberar etapa", request("release", release));

  const result = await until("síntese concluída", async () => {
    const data = await snapshot();
    return data.messages.some(post => post.text === spec.summary) && data;
  });
  assert.deepEqual(result.steps.map(step => step.state), ["done", "done"]);
  assert.equal(result.board[0].state, "done");
  assert.equal(result.board[0].running, false);
  await page.locator("#teamChat").tap();
  await page.getByText(spec.summary, {exact:true}).waitFor();
  await shot("05-sintese-na-sala");
  assert.deepEqual(writes, [request("start", plan), request("release", release)]);
  assert.deepEqual(pageErrors, []);
}

(async () => {
  const browser = await chromium.launch({args:["--disable-background-networking", "--disable-component-update"]});
  try {
    const context = await browser.newContext({
      viewport:{width:390, height:844}, isMobile:true, hasTouch:true, deviceScaleFactor:1,
      locale:"pt-BR", colorScheme:"dark", serviceWorkers:"block",
    });
    await context.route("**/*", route => new URL(route.request().url()).origin === link.origin
      ? route.continue() : route.abort());
    const page = await context.newPage();
    page.setDefaultTimeout(10000);
    try {
      await validate(page);
    } catch (error) {
      if (out) await page.screenshot({path:path.join(out, "falha-celular.png")});
      throw error;
    } finally {
      await context.close();
    }
  } finally {
    await browser.close();
  }
})().catch(error => {
  console.error(error.message.replaceAll(key, "[chave de teste]"));
  console.error(error.stack?.split("\n").filter(line => line.includes("validate_team_mobile_options.cjs")).join("\n"));
  process.exitCode = 1;
});
