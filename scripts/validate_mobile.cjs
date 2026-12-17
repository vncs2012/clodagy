// Invoked by validate_mobile.py. Only talks to that process's loopback fixture.
"use strict";
const assert = require("node:assert/strict");
const path = require("node:path");
const { chromium } = require("playwright");
const link = new URL(process.env.CLODAGY_TEST_URL);
const out = process.env.CLODAGY_TEST_OUT;
assert.equal(link.hostname, "127.0.0.1");

async function run(browser) {
  const context = await browser.newContext({
    viewport: {width:390, height:844}, isMobile:true, hasTouch:true,
    locale:"pt-BR", colorScheme:"dark", deviceScaleFactor:1
  });
  await context.grantPermissions(["notifications"], {origin:link.origin});
  const page = await context.newPage();
  page.setDefaultTimeout(7500);
  const failures = [];
  const requests = [];
  page.on("pageerror", e => failures.push(String(e)));
  page.on("console", msg => { if (msg.type() === "error") failures.push(msg.text()); });
  page.on("response", res => {
    if (res.status() >= 400) failures.push(res.status() + " " + new URL(res.url()).pathname);
  });
  page.on("request", req => {
    const url = new URL(req.url());
    if (url.origin !== link.origin || req.url().includes(link.hash.slice(1))) failures.push("URL externa ou chave enviada na URL");
    if (url.pathname === "/api") requests.push(req.postDataJSON());
  });
  const shot = async (name) => {
    if (out) await page.screenshot({path:path.join(out, name + ".png")});
  };
  const go = async section => {
    await page.tap('[data-page="' + section + '"]');
    await page.waitForSelector('body[data-section="' + section + '"]');
  };
  async function layout(width, theme, height = 844) {
    await page.setViewportSize({width, height});
    await page.emulateMedia({colorScheme:theme});
    await page.waitForFunction(w => document.documentElement.clientWidth === w, width);
    const bad = await page.evaluate(() => {
      const visible = s => [...document.querySelectorAll(s)].filter(e => e.getClientRects().length);
      const issues = [];
      if (document.documentElement.scrollWidth > innerWidth) issues.push("rolagem horizontal");
      for (const e of visible("button,input,select,textarea")) {
        if (!(e.labels?.length || e.textContent.trim() || e.getAttribute("aria-label") || e.title))
          issues.push("controle sem nome " + e.id);
      }
      for (const e of visible("#mainNav button,#refresh,#back,#minimize")) {
        const rect = e.getBoundingClientRect();
        if (rect.right > innerWidth + 1 || rect.x < -1 || rect.bottom > innerHeight + 1 ||
            rect.height < 38 || rect.width < 38) issues.push("navegação " + (e.id || e.dataset.page));
      }
      return issues;
    });
    assert.deepEqual(bad, [], "Layout " + width + " " + theme + " " + bad.join(", "));
  }
  try {
    await page.goto(link.origin);
    await page.fill("#link", "https://other.invalid/#" + "0".repeat(32));
    await page.click("#connect");
    await page.waitForSelector("#pairFeedback:not(:empty)");
    await page.fill("#link", link.href);
    await page.press("#link", "Enter");
    await page.waitForSelector("#taskList .task-button");
    assert.equal(page.url(), link.origin + "/");
    assert.equal(await page.evaluate(() => JSON.stringify(localStorage).includes(sessionStorage.getItem("clodagy-link"))), false);
    await page.evaluate(async () => { await navigator.serviceWorker.ready; });
    const manifest = await page.evaluate(async () => {
      const m = await (await fetch("/manifest.webmanifest")).json();
      for (const {src, sizes} of m.icons) {
        const image = new Image();
        image.src = src;
        await image.decode();
        if ([image.naturalWidth,image.naturalHeight].join("x") !== sizes) throw Error("Ícone inválido");
      }
      return m;
    });
    assert.equal(manifest.start_url, "/");
    assert.equal(manifest.display, "standalone");
    const cdp = await context.newCDPSession(page);
    const {installabilityErrors} = await cdp.send("Page.getInstallabilityErrors");
    assert.deepEqual(installabilityErrors, []);
    await shot("tarefas");
    await page.fill("#filter", "revisao");
    assert.equal(await page.locator(".task-button:visible").count(), 1);
    await page.locator(".task-button:visible").tap();
    await page.waitForSelector("#conversation");
    await page.fill("#message", "Rascunho");
    await page.tap("#minimize");
    await page.tap(".restore-task");
    assert.equal(await page.inputValue("#message"), "Rascunho");
    await page.tap("#back");
    await page.fill("#filter", "");
    await go("teams");
    assert.equal(await page.locator("#teamList").getByText("Revalidar formulário").count(), 0);
    await page.tap(".team-card");
    await page.waitForSelector("#teamMessages .inline-link");
    await shot("equipe");
    await page.tap("#teamBoard");
    await page.waitForSelector('#teamBoard[aria-pressed="true"]');
    const board = page.locator("#teamBoardPane");
    assert.equal(await board.locator("li").count(), 4);
    assert.deepEqual(await board.locator(".status").allTextContents(),
      ["Concluído", "Em andamento", "Bloqueado", "A fazer"]);
    assert.match(await board.locator('[data-card="1"]').innerText(), /Entrega em \[pasta de trabalho\]/);
    assert.match(await board.locator('[data-card="3"]').innerText(), /Sem responsável/);
    assert.doesNotMatch(await board.innerText(), /Descrição do cartão|Rodada em execução/);
    assert.equal(await board.locator("button,input,textarea,select,[contenteditable]").count(), 0);
    assert.equal(await page.locator("#teamComposer").isVisible(), false);
    await layout(320, "dark", 568);
    await layout(390, "dark");
    await shot("quadro");
    await page.tap("#teamsBack");
    await page.waitForSelector("#teamIndex");
    assert.equal(await board.locator("li").count(), 0);
    await page.tap(".team-card");
    await page.waitForSelector("#teamMessages .inline-link");
    await page.getByRole("button", {name:"Abrir conversa de Testes"}).tap();
    await page.waitForSelector("#messages:has-text('12 testes')");
    await page.tap("#back");
    await page.waitForSelector("#teamMessages .inline-link");
    await page.fill("#teamMessage", "Rascunho do telefone");
    await page.tap("#teamBoard");
    await page.tap("#teamFlow");
    await page.waitForSelector("#graph svg[width]");
    assert.equal(await page.locator("#graph .edge").count(), 4);
    const size = () => page.locator("#graph svg").getAttribute("width").then(Number);
    const fit = await size();
    const rect = await page.locator("#graph").boundingBox();
    const pinch = async (type, distance) => cdp.send("Input.dispatchTouchEvent", {type,
      touchPoints:distance ? [-1,1].map((direction, id) => ({
        id, x:rect.x+rect.width/2+direction*distance, y:rect.y+rect.height/2
      })) : []});
    await pinch("touchStart", 30);
    await pinch("touchMove", 50);
    await pinch("touchMove", 70);
    await pinch("touchEnd", 0);
    assert.ok(await size() > fit, "O gesto de pinça deve ampliar o fluxo");
    const before = await page.locator("#graph").evaluate(node => node.scrollLeft);
    const drag = async (type, x) => cdp.send("Input.dispatchTouchEvent", {type,
      touchPoints:x ? [{id:0,x:rect.x+x, y:rect.y+rect.height/2}] : []});
    await drag("touchStart", 260);
    for (const x of [230,200,170,140]) await drag("touchMove", x);
    await drag("touchEnd");
    await page.waitForFunction(offset => document.querySelector("#graph").scrollLeft > offset, before);
    await page.tap("#zoomFit");
    await page.tap("#zoomIn");
    assert.ok(await size() > fit);
    await page.tap("#zoomOut");
    await page.tap("#zoomFit");
    assert.equal(await size(), fit);
    await page.tap('#graph g[data-step="1"]');
    await page.waitForSelector(".step-info:has-text('Revisão')");
    await page.evaluate(() => document.querySelector("#teams").scrollTop = 0);
    await shot("fluxo");
    await page.tap("#steps .step-info button");
    await page.waitForSelector("#messages:has-text('e-mail')");
    await page.tap("#back");
    await page.tap("#teamChat");
    assert.equal(await page.inputValue("#teamMessage"), "Rascunho do telefone");
    await go("pending");
    await page.waitForSelector("#pendingList .line-button");
    await shot("pendencias");
    await go("dashboard");
    await page.waitForFunction(() => document.querySelector("#computer").textContent.includes("%"));
    await page.tap("#alerts");
    await page.waitForSelector('#alerts[aria-checked="true"]');
    await page.tap("#eco");
    await page.waitForSelector('#eco[aria-checked="true"]');
    await shot("painel");
    await page.waitForTimeout(400);
    const count = requests.length;
    await page.waitForTimeout(1700);
    assert.equal(requests.length, count, "Consulta extra no modo econômico");
    await Promise.all([
      page.waitForResponse(r => r.url().endsWith("/api"), {timeout:2500}),
      page.tap("#refresh")
    ]);
    assert.ok(requests.length > count);
    await page.tap("#eco");
    await page.tap("#install");
    await page.waitForSelector("#installHint");
    for (const width of [320,375,768,830,1440]) {
      for (const theme of ["light", "dark"]) {
        await layout(width, theme, width === 320 ? 568 : 844);
        await go("tasks");
        await layout(width, theme);
        await go("teams");
        await page.tap(".team-card");
        await page.tap("#teamFlow");
        await page.waitForSelector("#graph svg[width]");
        await layout(width, theme);
        if (width === 375 && theme === "light") await shot("fluxo-claro");
        await go("dashboard");
      }
    }
    await layout(390, "dark");
    await go("teams");
    await page.tap("#newRoom");
    await page.keyboard.press("Escape");
    await page.waitForSelector("#roomDialog", {state:"hidden"});
    await page.tap("#newRoom");
    assert.equal(await page.inputValue("#roomProject"), "");
    await page.selectOption("#roomProject", {label:"Oficina"});
    await page.fill("#roomName", "Equipe do projeto");
    await shot("nova-sala");
    await page.tap("#createRoom");
    await page.waitForSelector("#teamHead:has-text('Equipe do projeto'):has-text('Oficina')");
    await page.waitForSelector("#teamBoard", {state:"hidden"});
    assert.equal(await board.locator("li").count(), 0);
    await page.tap("#teamsBack");
    await page.tap("#newRoom");
    assert.equal(await page.inputValue("#roomProject"), "");
    await page.fill("#roomName", "Planejamento");
    await page.tap("#createRoom");
    await page.waitForSelector("#teamHead:has-text('Planejamento')");
    assert.equal(await page.locator("#teamMessages .message").count(), 0);
    for (const text of ["Pergunta-33", "Verifique o cadastro e revise a entrega."]) {
      await page.fill("#teamMessage", text);
      await page.tap("#teamSend");
      await page.waitForSelector(text === "Pergunta-33" ? "#teamMessages:has-text('Resposta direta')" : "#teamHead .callout");
    }
    await page.tap("#teamFlow");
    await page.waitForSelector("#steps .line-button");
    await shot("plano");
    await go("pending");
    await page.waitForSelector("#pendingList:has-text('Plano da rodada')");
    assert.equal(await page.locator("#pendingList .line-button:has-text('Planejamento')").count(), 1);
    await shot("pendencias");
    await page.tap("#pendingList .line-button:has-text('Planejamento')");
    await page.waitForSelector("#teamHead:has-text('Planejamento')");
    await page.waitForSelector("#graph svg[width]");
    await page.waitForFunction(async () => {
      const worker = await navigator.serviceWorker.ready;
      const notes = await worker.getNotifications();
      return notes.some(n => n.body.includes("Decisão de equipe") || n.body.includes("atualizações"));
    });
    assert.equal(requests.filter(r => r.op === "team_create").length, 2);
    assert.equal(requests.filter(r => r.op === "team_send").length, 2);
    assert.equal(requests.filter(r => r.op !== "snapshot").length, 4);
    // Reproduce a fast failure and subsequent recovery without invoking another CLI.
    await go("dashboard");
    await page.tap("#eco");
    await page.waitForSelector('#eco[aria-checked="true"]');
    await page.waitForTimeout(400);
    for (const [pending, expected] of [["failure","Falha em uma tarefa"], ["decision","Aprovação pendente"], [null,"Resposta concluída"]]) {
      await page.route("**/api", async route => {
        const response = await route.fetch();
        const data = await response.json();
        const task = data.tasks.find(t => t.id === 1);
        Object.assign(task, {pending, attention:pending === "decision", completed:!pending, lastMessage:pending ? 3 : 4});
        await route.fulfill({response, json:data});
      }, {times:1});
      await page.tap("#refresh");
      await page.waitForFunction(async text => {
        const notes = await (await navigator.serviceWorker.ready).getNotifications();
        return notes.some(n => n.body === text);
      }, expected);
    }
    await page.tap("#alerts");
    await page.waitForSelector('#alerts[aria-checked="false"]');
    await page.reload();
    await page.waitForSelector("#taskList .task-button");
    assert.equal(await page.evaluate(async () => (await caches.keys()).length), 0);
    assert.deepEqual(failures, []);
    // Revoke the link while the board is open so stale DOM is checked without a reload.
    await go("teams");
    await page.getByRole("button", {name:/Entrega local/}).tap();
    await page.tap("#teamBoard");
    await board.waitFor();
    await page.route("**/api", route => route.continue({headers:{
      ...route.request().headers(), authorization:"Bearer " + "0".repeat(32)
    }}), {times:1});
    await page.tap("#refresh");
    await page.waitForSelector("#pairFeedback:not(:empty)");
    assert.equal(await page.evaluate(() => sessionStorage.getItem("clodagy-link")), null);
    assert.equal(await page.locator(".task-button").count(), 0);
    assert.equal(await board.locator("li").count(), 0);
    assert.ok(failures.includes("401 /api"));
    console.log("Pareamento, PWA, tarefas, sala, quadro, fluxo, pendências, alertas, monitor e economia OK.");
  } catch (e) {
    await shot("falha");
    console.error(failures, (await page.locator("body").innerText()).slice(-740));
    throw e;
  } finally { await context.close(); }
}

(async () => {
  const browser = await chromium.launch({args:["--disable-background-networking","--disable-component-update"]});
  try { await run(browser); } finally { await browser.close(); }
})().catch(e => { console.error(e.message.replaceAll(link.hash, "#…"), e.stack?.split("\n").filter(l => l.includes("validate_mobile.cjs")).join("\n")); process.exitCode = 1; });
