// Invoked by validate_team_mobile.py against its disposable desktop and loopback link.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const {setTimeout: delay} = require("node:timers/promises");
const {chromium} = require("playwright");

const link = new URL(process.env.CLODAGY_TEST_URL);
const out = process.env.CLODAGY_TEST_OUT;
const control = process.env.CLODAGY_TEST_HOME;
const evidence = process.env.CLODAGY_TEST_EVIDENCE;
const rejection = process.env.CLODAGY_TEST_REJECTION;
const goal = "@todos " + process.env.CLODAGY_TEST_GOAL;
const primary = "Decisões pelo celular";
const secondary = "Outra sala";
const firstCard = "#3 · Conferir protocolo 71 · Triagem";
const nextCards = ["#4 · Pesquisa de origem 82 · Pesquisa", "#5 · Conferir etiqueta 93 · Triagem"];
const versionPattern = /^[a-f0-9]{32}$/;
assert.equal(link.hostname, "127.0.0.1");
assert.equal(link.protocol, "http:");

async function until(label, check) {
  const end = Date.now() + 14000;
  while (Date.now() < end) {
    const value = await check();
    if (value) return value;
    await delay(150);
  }
  assert.fail("Tempo esgotado: " + label);
}

class MobileTeam {
  constructor(page) {
    this.page = page;
    this.dialog = page.locator("#teamDecisionDialog");
    this.actions = page.locator("#teamDecisions");
    this.batch = page.locator("#teamBatch");
    this.writes = [];
    this.errors = [];
    page.on("pageerror", error => this.errors.push(error.message));
    page.on("request", request => {
      if (new URL(request.url()).origin !== link.origin || request.url().includes(link.hash.slice(1))) {
        this.errors.push("URL externa ou chave visível na URL.");
      }
      if (request.url() === link.origin + "/api") {
        const body = request.postDataJSON();
        if (body.op !== "snapshot") this.writes.push(body);
      }
    });
  }

  async shot(name) {
    assert.equal(await this.page.evaluate(() => document.documentElement.scrollWidth), this.page.viewportSize().width);
    if (out) await this.page.screenshot({path: path.join(out, name + ".png")});
  }

  async post(data, status = 200) {
    const result = await this.page.request.post(link.origin + "/api", {
      data, headers: {origin:link.origin, authorization:"Bearer " + link.hash.slice(1)}, timeout:5500
    });
    const body = await result.json();
    assert.equal(result.status(), status, JSON.stringify(body));
    assert.equal(result.headers()["cache-control"], "no-store");
    if (status !== 200) assert.ok(body.error, body);
    await result.dispose();
    return body;
  }

  snapshot(team) {
    return this.post({op:"snapshot", teams:true, team});
  }

  async waitAction(team, kind, step) {
    const action = await until(kind + " " + team, async () => {
      const data = await this.snapshot(team);
      assert.equal(data.teamControl, true);
      const item = data.team.actions.find(item => item.kind === kind && item.step === step);
      if (item) assert.ok(data.decisions.some(d => d.team === team && d.actionable === true));
      return item;
    });
    assert.match(action.version, versionPattern);
    return action.version;
  }

  async rejected(team, version, choice, status = 409, fields = {}) {
    await delay(300);
    const body = await this.post({op:"team_decide", team, version, choice, ...fields}, status);
    await delay(300);
    return body;
  }

  desktop(command) {
    return fs.writeFile(path.join(control, command), "", {flag:"wx"});
  }

  async go(section) {
    await this.page.locator(`[data-page="${section}"]`).tap();
    await this.page.locator(`body[data-section="${section}"]`).waitFor();
  }

  async pair() {
    await this.page.goto(link.href);
    await this.page.locator("#mainNav").waitFor();
    assert.equal(this.page.url(), link.origin + "/");
  }

  async createPreview(name) {
    await this.go("teams");
    await this.page.locator("#newRoom").tap();
    await this.page.locator("#roomProject").selectOption({label:"Projeto"});
    await this.page.locator("#roomName").fill(name);
    const {id: room} = await this.submit(this.page.locator("#createRoom"), "team_create");
    await this.page.locator("#teamHead").getByRole("heading", {name, exact:true}).waitFor();
    await this.sendGoal();
    return room;
  }

  async sendGoal() {
    await this.page.locator("#teamChat").tap();
    await this.page.locator("#teamMessage").fill(goal);
    await this.submit(this.page.locator("#teamSend"), "team_send");
    await this.page.locator("#teamFlow").tap();
  }

  async submit(control, op) {
    const [result] = await Promise.all([
      this.page.waitForResponse(response => response.url() === link.origin + "/api" &&
        response.request().postDataJSON()?.op === op),
      control.tap()
    ]);
    assert.equal(result.status(), 200, await result.text());
    return result.json();
  }

  async reviewPending(name, locality) {
    await this.go("pending");
    const row = this.page.locator("#pendingList .line-button")
      .filter({hasText:name}).filter({hasText:locality});
    await row.waitFor();
    return row;
  }

  async review(name, container = this.actions) {
    const writes = this.writes.length;
    await container.getByRole("button", {name, exact:true}).tap();
    await this.dialog.waitFor();
    assert.equal(this.writes.length, writes, "Abrir a confirmação enviou uma decisão.");
  }

  async confirm(name, team, version, choice, text) {
    const [result] = await Promise.all([
      this.page.waitForResponse(response => response.url() === link.origin + "/api" &&
        response.request().postDataJSON()?.op === "team_decide"),
      this.dialog.getByRole("button", {name, exact:true}).tap()
    ]);
    assert.equal(result.status(), 200, await result.text());
    assert.equal((await result.json()).ok, true);
    const fields = text === undefined ? {} : {evidence:text};
    assert.deepEqual(result.request().postDataJSON(), {op:"team_decide", team, version, choice, ...fields});
    await this.dialog.waitFor({state:"hidden"});
  }

  async waitStates(team, expected) {
    return until("estados " + expected.join(", "), async () => {
      const {team: detail} = await this.snapshot(team);
      return detail.steps.map(step => step.state).join() === expected.join() && detail;
    });
  }

  async openBatch(name) {
    await this.go("teams");
    await this.page.locator(".team-card").filter({hasText:name}).tap();
    await this.page.locator("#teamFlow").tap();
    await this.batch.getByRole("heading", {name:"Lote de cartões", exact:true}).waitFor();
  }
}

async function decisions(mobile) {
  const {page, dialog, actions} = mobile;
  assert.equal((await mobile.snapshot()).teamControl, false);
  const team = await mobile.createPreview(primary);
  const desktopOnly = await mobile.reviewPending(primary, "no computador");
  const {decisions: waiting, team: disabled} = await mobile.snapshot(team);
  assert.deepEqual(disabled.actions ?? [], []);
  assert.equal(waiting.find(item => item.team === team)?.actionable, false);
  await mobile.shot("01-pendencia-somente-no-computador");
  await desktopOnly.tap();
  await page.locator('#teamFlow[aria-pressed="true"]').waitFor();
  assert.equal(await actions.getByRole("button", {name:"Revisar plano"}).isVisible(), false);
  await mobile.rejected(team, "f".repeat(32), "start");
  const other = await mobile.createPreview(secondary);

  await mobile.desktop("enable-team-control");
  await until("permissão ativada no desktop", async () => (await mobile.snapshot()).teamControl);
  const plan = await mobile.waitAction(team, "plan", null);
  const otherPlan = await mobile.waitAction(other, "plan", null);
  assert.notEqual(plan, otherPlan);
  await mobile.rejected(other, plan, "start");
  await mobile.rejected(team, otherPlan, "start");
  await mobile.rejected(team, plan, "deny");

  const actionable = await mobile.reviewPending(primary, "no celular");
  await mobile.shot("02-pendencia-acionavel");
  await actionable.tap();
  await mobile.review("Revisar plano");
  await dialog.getByRole("heading", {name:"Implementação", exact:true}).waitFor();
  await mobile.shot("03-confirmacao-plano");
  await dialog.getByRole("button", {name:"Voltar", exact:true}).tap();
  await dialog.waitFor({state:"hidden"});
  assert.equal(await mobile.waitAction(team, "plan", null), plan);
  assert.equal(mobile.writes.filter(item => item.op === "team_decide").length, 0);
  await mobile.review("Revisar plano");
  await mobile.confirm("Iniciar plano", team, plan, "start");
  const release = await mobile.waitAction(team, "release", 1);
  await mobile.rejected(team, plan, "start");
  await mobile.review("Revisar liberação · QA");
  await mobile.shot("04-confirmacao-liberacao");
  await mobile.confirm("Liberar etapa", team, release, "release");
  const verdict = await mobile.waitAction(team, "verdict", 1);
  await mobile.rejected(team, release, "release");
  await mobile.rejected(team, verdict, "approve", 400, {evidence:" \n "});
  await mobile.review("Revisar parecer · QA");
  const input = dialog.getByLabel("Evidência (obrigatória)", {exact:true});
  const approve = dialog.getByRole("button", {name:"Aprovar parecer", exact:true});
  const reject = dialog.getByRole("button", {name:"Reprovar parecer", exact:true});
  assert.equal(await approve.isEnabled(), false);
  assert.equal(await reject.isEnabled(), false);
  await input.fill(evidence);
  assert.equal(await approve.isEnabled(), true);
  await mobile.shot("05-parecer-com-evidencia");

  await mobile.desktop("disable-team-control");
  await until("permissão revogada no desktop", async () => !(await mobile.snapshot()).teamControl);
  assert.deepEqual((await mobile.snapshot(team)).team.actions ?? [], []);
  await mobile.rejected(team, verdict, "approve", 409, {evidence});
  await dialog.locator("#teamDecisionError:not(:empty)").waitFor();
  assert.equal(await approve.isVisible(), false);
  assert.equal(await input.isVisible(), false);
  await mobile.shot("06-confirmacao-revogada");
  await dialog.getByRole("button", {name:"Fechar", exact:true}).tap();
  await mobile.desktop("restore-team-control");
  await until("permissão restaurada no desktop", async () => (await mobile.snapshot()).teamControl);
  const restored = await mobile.waitAction(team, "verdict", 1);
  assert.notEqual(restored, verdict);
  await mobile.rejected(team, verdict, "approve", 409, {evidence});
  await mobile.review("Revisar parecer · QA");
  assert.equal(await input.inputValue(), "");
  await input.fill(evidence);
  await mobile.confirm("Aprovar parecer", team, restored, "approve", evidence);
  await mobile.waitStates(team, ["done", "done", "done"]);
  await mobile.rejected(team, restored, "approve", 409, {evidence});

  await (await mobile.reviewPending(secondary, "no celular")).tap();
  const remaining = await mobile.waitAction(other, "plan", null);
  await mobile.review("Revisar plano");
  await mobile.confirm("Descartar plano", other, remaining, "discard");
  await until("plano descartado", async () => !(await mobile.snapshot(other)).team.actions.length);
  await mobile.sendGoal();
  const recreated = await mobile.waitAction(other, "plan", null);
  assert.notEqual(recreated, remaining);
  await mobile.rejected(other, remaining, "start");
  await mobile.review("Revisar plano");
  await mobile.confirm("Iniciar plano", other, recreated, "start");
  const denied = await mobile.waitAction(other, "release", 1);
  await mobile.review("Revisar liberação · QA");
  await mobile.confirm("Recusar etapa", other, denied, "deny");
  await mobile.waitStates(other, ["done", "cancelled", "blocked"]);

  const failedRoom = await mobile.createPreview("Sala de reprovação");
  const startFailed = await mobile.waitAction(failedRoom, "plan", null);
  await mobile.review("Revisar plano");
  await mobile.confirm("Iniciar plano", failedRoom, startFailed, "start");
  const releaseFailed = await mobile.waitAction(failedRoom, "release", 1);
  await mobile.review("Revisar liberação · QA");
  await mobile.confirm("Liberar etapa", failedRoom, releaseFailed, "release");
  const failedVerdict = await mobile.waitAction(failedRoom, "verdict", 1);
  await page.setViewportSize({width:320, height:640});
  await mobile.review("Revisar parecer · QA");
  await input.fill(rejection);
  const bounds = await reject.boundingBox();
  assert.ok(bounds.x >= 0 && bounds.x + bounds.width <= 320 && bounds.y + bounds.height <= 640, bounds);
  await mobile.shot("07-reprovacao-em-320-pixels");
  await mobile.confirm("Reprovar parecer", failedRoom, failedVerdict, "reject", rejection);
  await mobile.waitStates(failedRoom, ["done", "rejected", "blocked"]);
  assert.deepEqual(mobile.writes.filter(write => write.op === "team_decide").map(write => write.choice),
    ["start", "release", "approve", "discard", "start", "deny", "start", "release", "reject"]);
}

async function batch(mobile) {
  const {batch: pane, dialog} = mobile;
  const team = "room:2";
  await mobile.openBatch("Sala de validação");
  const readOnly = await mobile.snapshot(team);
  assert.equal(readOnly.teamControl, false);
  assert.equal(readOnly.team.batch.current, firstCard);
  assert.equal(readOnly.team.batch.version, null);
  assert.equal(await pane.getByRole("button", {name:"Parar após este cartão"}).isVisible(), false);
  await mobile.shot("01-lote-somente-acompanhamento");
  await mobile.desktop("enable-team-control");
  const before = await until("lote acionável", async () => {
    const state = await mobile.snapshot(team);
    return state.teamControl && state.team.batch.version && state.team.batch;
  });
  assert.equal(before.completed, 0);
  assert.equal(before.total, 3);
  assert.equal(before.current, firstCard);
  assert.deepEqual(before.next, nextCards);
  assert.match(before.version, versionPattern);
  assert.equal(before.waiting, false);
  assert.equal(before.stopping, false);
  await pane.getByText(firstCard, {exact:false}).first().waitFor();
  assert.ok((await pane.innerText()).includes(nextCards[0]));
  await pane.getByRole("button", {name:"Parar após este cartão", exact:true}).waitFor();
  await mobile.shot("02-lote-em-andamento");
  await mobile.review("Parar após este cartão", pane);
  await mobile.shot("03-confirmacao-parada");
  await mobile.confirm("Confirmar parada", team, before.version, "stop");
  const stopping = await until("parada registrada", async () => {
    const state = (await mobile.snapshot(team)).team.batch;
    return state.stopping && state;
  });
  assert.equal(stopping.current, firstCard);
  assert.equal(stopping.completed, 0);
  assert.equal(stopping.version, null);
  await pane.getByText("Encerrando", {exact:false}).first().waitFor();
  await mobile.shot("04-aguardando-cartao-atual");
  assert.equal(await dialog.isVisible(), false);
  await mobile.rejected(team, before.version, "stop");
  await mobile.desktop("release-first-card");

  const ended = await until("resultado do lote", async () => {
    const state = (await mobile.snapshot(team)).team.batch;
    return state?.result && state;
  });
  assert.equal(ended.completed, 1);
  assert.equal(ended.total, 3);
  assert.equal(ended.tokens, 100);
  assert.equal(ended.current, null);
  assert.equal(ended.version, null);
  assert.match(ended.result, /Parada solicitada/);
  await pane.getByText(/Parada solicitada/).waitFor();
  await mobile.shot("05-lote-encerrado");
  assert.deepEqual(mobile.writes.map(write => write.op), ["team_decide"]);
}

async function waiting(mobile) {
  const {batch: pane} = mobile;
  const team = "room:3";
  await mobile.openBatch("Segunda sala");
  const {team: detail, teamControl} = await mobile.snapshot(team);
  const before = detail.batch;
  assert.equal(teamControl, true);
  assert.equal(before.waiting, true);
  assert.equal(before.completed, 0);
  assert.equal(before.total, 1);
  assert.equal(before.tokens, 0);
  assert.equal(before.current, nextCards[0]);
  assert.equal(detail.steps[0].taskId, null);
  assert.match(before.version, versionPattern);
  await pane.getByText("Aguardando início", {exact:true}).waitFor();
  await mobile.shot("01-lote-aguardando-vaga");
  await mobile.review("Cancelar lote", pane);
  await mobile.shot("02-confirmacao-cancelamento");
  await mobile.confirm("Confirmar cancelamento", team, before.version, "stop");
  const receipt = await mobile.waitStates(team, ["cancelled"]);
  assert.equal(receipt.steps[0].taskId, null);
  const ended = await until("lote cancelado", async () => {
    const {team: detail} = await mobile.snapshot(team);
    return detail.batch?.result && detail.batch;
  });
  assert.equal(ended.completed, 0);
  assert.equal(ended.total, 1);
  assert.equal(ended.tokens, 0);
  assert.equal(ended.current, null);
  assert.equal(ended.version, null);
  assert.match(ended.result, /Lote cancelado antes de iniciar o cartão/);
  await pane.getByText(ended.result, {exact:true}).waitFor();
  await mobile.shot("03-lote-cancelado-sem-iniciar");
  await mobile.rejected(team, before.version, "stop");
  assert.deepEqual(mobile.writes.map(write => write.op), ["team_decide"]);
}

(async () => {
  const browser = await chromium.launch({args:["--disable-background-networking", "--disable-component-update"]});
  const context = await browser.newContext({
    viewport:{width:390, height:844}, isMobile:true, hasTouch:true, deviceScaleFactor:1,
    locale:"pt-BR", colorScheme:"dark"
  });
  try {
    const page = await context.newPage();
    page.setDefaultTimeout(10000);
    const mobile = new MobileTeam(page);
    try {
      await mobile.pair();
      const scenarios = {decisions, batch, waiting};
      await scenarios[process.env.CLODAGY_TEST_SCENARIO](mobile);
      assert.deepEqual(mobile.errors, []);
    } catch (error) {
      if (out) await page.screenshot({path:path.join(out, "falha-celular.png")});
      throw error;
    }
  } finally {
    await context.close();
    await browser.close();
  }
})().catch(error => {
  console.error(error.message.replaceAll(link.hash, "#…"));
  console.error(error.stack?.split("\n").filter(line => line.includes("validate_team_mobile.cjs")).join("\n"));
  process.exitCode = 1;
});
