// Invoked by validate_team_mobile_advanced.py against a disposable desktop.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");
const {chromium} = require("playwright");

const link = new URL(process.env.CLODAGY_TEST_URL);
const out = process.env.CLODAGY_TEST_OUT;
const home = process.env.CLODAGY_TEST_HOME;
const spec = JSON.parse(process.env.CLODAGY_TEST_SPEC);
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

function privateContentAbsent(value) {
  for (const text of spec.private) {
    assert.ok(!value.includes(text), "A prévia móvel expôs conteúdo interno da instalação.");
  }
}

async function desktop(command) {
  await fs.writeFile(path.join(home, command), "", {flag:"wx"});
}

async function assertNoTurns() {
  const log = await fs.readFile(path.join(home, "turns.jsonl"), "utf8").catch(error => {
    if (error.code === "ENOENT") return "";
    throw error;
  });
  assert.equal(log, "", "Uma rodada foi enviada antes de ser aprovada.");
}

class Mobile {
  constructor(page) {
    this.page = page;
    this.dialog = page.locator("#teamDecisionDialog");
    this.reviewButton = page.locator("#teamDecisions").getByRole("button", {name:"Revisar plano", exact:true});
    this.writes = [];
    this.errors = [];
    page.on("pageerror", error => this.errors.push(error.message));
    page.on("request", request => {
      if (new URL(request.url()).origin !== link.origin || request.url().includes(key)) {
        this.errors.push("Requisição externa ou chave visível na URL.");
      }
      if (request.url() === api) {
        const body = request.postDataJSON();
        if (body.op !== "snapshot") this.writes.push(body);
      }
    });
  }

  async post(data, status = 200) {
    const response = await this.page.request.post(api, {
      data, headers:{origin:link.origin, authorization:"Bearer " + key}, timeout:5500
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

  snapshot(team) {
    return this.post({op:"snapshot", teams:true, team});
  }

  async reject(decision) {
    // The loopback controller spaces writes by at least 250 ms.
    await delay(300);
    await this.post(decision, 409);
  }

  async navigate(section) {
    await this.page.locator(`[data-page="${section}"]`).tap();
    await this.page.locator(`body[data-section="${section}"]`).waitFor();
  }

  async submit(button, op) {
    // Respect the controller's 250 ms write interval, also after a 409.
    await delay(300);
    const [response] = await Promise.all([
      this.page.waitForResponse(res => res.url() === api && res.request().postDataJSON()?.op === op),
      button.tap(),
    ]);
    assert.equal(response.status(), 200, await response.text());
    return response.json();
  }

  async createPreview(name, template, goal) {
    await this.navigate("teams");
    const ui = id => this.page.locator("#" + id);
    await ui("newRoom").tap();
    await ui("template").selectOption({label:template});
    await ui("roomProject").selectOption({label:"Projeto"});
    await ui("roomName").fill(name);
    const {id} = await this.submit(ui("createRoom"), "team_create");
    await this.heading(name).waitFor();
    await ui("teamMessage").fill("@todos " + goal);
    await this.submit(ui("teamSend"), "team_send");
    await ui("teamFlow").tap();
    return id;
  }

  heading(name) {
    return this.page.locator("#teamHead").getByRole("heading", {name, exact:true});
  }

  async openPending(name, locality) {
    await this.navigate("pending");
    const row = this.page.locator("#pendingList .line-button").filter({hasText:name}).filter({hasText:locality});
    await row.tap();
    await this.heading(name).waitFor();
    await this.page.locator('#teamFlow[aria-pressed="true"]').waitFor();
  }

  waitPlan(team, before) {
    return until("plano avançado de " + team, async () => {
      const snapshot = await this.snapshot(team);
      assert.equal(snapshot.teamControl, true);
      const action = snapshot.team.actions?.find(item => item.kind === "plan" && item.version !== before);
      if (!action) return null;
      assert.equal(action.advanced, true);
      assert.equal(action.step, null);
      assert.match(action.version, /^[a-f0-9]{32}$/);
      assert.ok(snapshot.decisions.some(item => item.team === team && item.actionable === true));
      privateContentAbsent(JSON.stringify(snapshot));
      return action;
    });
  }

  async review() {
    const writes = this.writes.length;
    await this.reviewButton.tap();
    await this.dialog.waitFor();
    assert.equal(this.writes.length, writes, "Abrir a revisão enviou uma decisão.");
    await this.dialog.getByRole("heading", {name:"Revisar plano", exact:true}).waitFor();
    privateContentAbsent(await this.dialog.innerText());
  }

  button(name) {
    return this.dialog.getByRole("button", {name, exact:true});
  }

  async close(name) {
    await this.button(name).tap();
    await this.dialog.waitFor({state:"hidden"});
  }

  async confirm(name, expected) {
    const result = await this.submit(this.button(name), "team_decide");
    assert.equal(result.ok, true);
    assert.deepEqual(this.writes.at(-1), expected);
    await this.dialog.waitFor({state:"hidden"});
  }

  async shot(name) {
    const width = this.page.viewportSize().width;
    assert.equal(await this.page.evaluate(() => document.documentElement.scrollWidth), width);
    if (out) await this.page.screenshot({path:path.join(out, name + ".png")});
  }
}

function decision(team, version, choice) {
  return {op:"team_decide", team, version, choice, reviewVersion:1};
}

function checkNative(action) {
  assert.deepEqual(action.skill, {name:spec.skill, routes:spec.routes});
  assert.deepEqual(action.steps.map(step => step.role), [spec.nativeRole]);
  assert.equal(action.goal, spec.nativeGoal);
}

async function completed(mobile, team) {
  return until("conclusão da rodada de " + team, async () => {
    const {team: detail} = await mobile.snapshot(team);
    if (detail.steps.length !== 1 || detail.steps[0].state !== "done") return null;
    assert.ok(detail.steps[0].taskId);
    return detail;
  });
}

async function validate(mobile) {
  const {page, dialog} = mobile;
  await page.goto(link.href);
  await page.locator("#mainNav").waitFor();
  assert.equal(page.url(), link.origin + "/");

  assert.equal((await mobile.snapshot()).teamControl, false);
  const team = await mobile.createPreview(spec.nativeRoom, spec.nativeTemplate, spec.nativeGoal);
  await mobile.openPending(spec.nativeRoom, "no computador");
  const disabled = await mobile.snapshot(team);
  assert.equal(disabled.decisions.find(item => item.team === team)?.actionable, false);
  assert.deepEqual(disabled.team.actions ?? [], []);
  assert.equal(await mobile.reviewButton.isVisible(), false);
  await mobile.reject({op:"team_decide", team, version:"f".repeat(32), choice:"start"});
  await mobile.shot("01-revisao-no-computador");
  await assertNoTurns();

  await desktop("enable-team-control");
  await until("permissão ativada", async () => (await mobile.snapshot()).teamControl);
  const first = await mobile.waitPlan(team);
  checkNative(first);
  for (const choice of ["start", "discard"]) {
    await mobile.reject({op:"team_decide", team, version:first.version, choice});
  }
  assert.equal((await mobile.waitPlan(team)).version, first.version);
  await assertNoTurns();

  await mobile.openPending(spec.nativeRoom, "no celular");
  await mobile.review();
  await dialog.getByRole("heading", {name:"Recursos do plano", exact:true}).waitFor();
  await dialog.getByText(spec.skill, {exact:true}).waitFor();
  await dialog.getByText(/A skill roda no computador com as permissões da CLI/).waitFor();
  for (const route of spec.routes) {
    await dialog.getByText(route.title, {exact:true}).waitFor();
    for (const stage of route.stages) await dialog.getByText(stage, {exact:true}).waitFor();
  }
  await mobile.shot("02-revisao-skill-nativa");
  await mobile.close("Voltar");
  assert.equal((await mobile.waitPlan(team)).version, first.version);
  await assertNoTurns();

  await mobile.review();
  await desktop("alterar-skill");
  await until("alteração local da skill", async () => fs.access(path.join(home, "skill-alterada"))
    .then(() => true, error => {
      if (error.code === "ENOENT") return false;
      throw error;
    }));
  await mobile.reject(decision(team, first.version, "start"));
  const updated = await mobile.waitPlan(team, first.version);
  checkNative(updated);
  await dialog.getByRole("alert").filter({hasText:"Esta decisão mudou"}).waitFor();
  assert.equal(await mobile.button("Iniciar plano").isVisible(), false);
  assert.equal(await mobile.button("Descartar plano").isVisible(), false);
  await mobile.shot("03-revisao-vencida");
  await mobile.close("Fechar");

  const discardTeam = await mobile.createPreview(spec.discardRoom, spec.nativeTemplate, spec.nativeGoal);
  const discardPlan = await mobile.waitPlan(discardTeam);
  checkNative(discardPlan);
  await mobile.review();
  await mobile.confirm("Descartar plano", decision(discardTeam, discardPlan.version, "discard"));
  await until("sala preservada após descartar", async () => {
    const state = await mobile.snapshot(discardTeam);
    assert.equal(state.team.id, discardTeam);
    assert.equal(state.team.name, spec.discardRoom);
    return !(state.team.actions ?? []).length && state.team.composer.enabled && state.team.state === "idle";
  });
  await mobile.heading(spec.discardRoom).waitFor();
  await page.locator("#teamChat").tap();
  await page.getByText("Plano descartado pelo celular. Nenhum agente da rodada foi iniciado.", {exact:true}).waitFor();
  await mobile.shot("04-sala-preservada-apos-descarte");
  await assertNoTurns();

  await mobile.openPending(spec.nativeRoom, "no celular");
  await page.setViewportSize({width:320, height:640});
  await mobile.review();
  const stage = dialog.getByText(spec.routes[0].stages[0], {exact:true});
  await stage.scrollIntoViewIfNeeded();
  for (const name of ["Iniciar plano", "Descartar plano", "Voltar"]) {
    const box = await mobile.button(name).boundingBox();
    assert.ok(box && box.x >= 0 && box.x + box.width <= 320 && box.y + box.height <= 640, box);
  }
  await mobile.shot("05-skill-em-320-pixels");
  const start = decision(team, updated.version, "start");
  await mobile.confirm("Iniciar plano", start);
  const native = await completed(mobile, team);
  const {detail} = await mobile.post({op:"snapshot", task:native.steps[0].taskId});
  assert.ok(detail.messages.some(message => message.text === spec.result), detail.messages);
  await mobile.reject(start);

  const modelTeam = await mobile.createPreview(spec.modelRoom, spec.modelTemplate, spec.modelGoal);
  const model = await mobile.waitPlan(modelTeam);
  assert.equal(model.skill ?? null, null);
  assert.equal(model.steps[0].role, spec.modelRole);
  assert.equal(model.steps[0].effort, "Extra alto");
  assert.equal(model.steps[0].model, "fixture");
  await mobile.review();
  await dialog.getByText("Modelo", {exact:true}).waitFor();
  await dialog.getByText("Extra alto", {exact:true}).scrollIntoViewIfNeeded();
  await mobile.shot("06-modelo-e-esforco");
  const modelStart = decision(modelTeam, model.version, "start");
  await mobile.confirm("Iniciar plano", modelStart);
  await completed(mobile, modelTeam);

  assert.deepEqual(mobile.writes.map(write => write.op), [
    "team_create", "team_send", "team_create", "team_send", "team_decide", "team_decide",
    "team_create", "team_send", "team_decide",
  ]);
  assert.deepEqual(mobile.writes.filter(write => write.op === "team_decide"), [
    decision(discardTeam, discardPlan.version, "discard"), start, modelStart,
  ]);
  assert.deepEqual(mobile.errors, []);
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
      await validate(new Mobile(page));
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
  console.error(error.stack?.split("\n").filter(line => line.includes("validate_team_mobile_advanced.cjs")).join("\n"));
  process.exitCode = 1;
});
