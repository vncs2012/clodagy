// Invoked by validate_mobile.py. Only talks to that process's loopback fixture.
"use strict";
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const path = require("node:path");
const { chromium } = require("playwright");
const link = new URL(process.env.CLODAGY_TEST_URL);
const out = process.env.CLODAGY_TEST_OUT;
assert.equal(link.hostname, "127.0.0.1");

async function run() {
  // Installability requires a non-incognito context. Use a disposable profile
  // and full Chromium, since the headless shell cannot display notifications.
  const context = await chromium.launchPersistentContext("", {
    channel:"chromium", args:["--disable-background-networking","--disable-component-update"],
    viewport: {width:390, height:844}, isMobile:true, hasTouch:true,
    locale:"pt-BR", colorScheme:"dark", deviceScaleFactor:1
  });
  await context.grantPermissions(["notifications"], {origin:link.origin});
  context.setDefaultTimeout(7500);
  const failures = [];
  const requests = [];
  context.on("weberror", e => failures.push(String(e.error())));
  context.on("console", msg => { if (msg.type() === "error") failures.push(msg.text()); });
  context.on("response", res => {
    if (res.status() >= 400) failures.push(res.status() + " " + new URL(res.url()).pathname);
  });
  context.on("request", req => {
    const url = new URL(req.url());
    if (url.origin !== link.origin || req.url().includes(link.hash.slice(1))) failures.push("URL externa ou chave enviada na URL");
    if (url.pathname === "/api") requests.push(req.postDataJSON());
  });
  let page = await context.newPage();
  async function reopenApp() {
    await page.close();
    page = await context.newPage();
    await page.goto(link.origin);
    await page.waitForSelector("#pair");
    assert.equal(await page.evaluate(() => sessionStorage.getItem("clodagy-link")), null);
    assert.equal(await page.inputValue("#link"), "");
  }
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
      for (const e of visible("#recentList,#recentList button")) {
        if (e.scrollWidth > e.clientWidth + 1) issues.push("link recente cortado");
      }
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
    const installedPage = await context.newPage();
    await installedPage.goto(link.origin + "/?app=1");
    await installedPage.waitForSelector("#pair");
    await installedPage.evaluate(() => { window.samePairDocument = true; });
    assert.equal(await installedPage.locator("#install").evaluate(button => button.hidden), true);
    await installedPage.fill("#link", link.href);
    await installedPage.tap("#connect");
    await installedPage.waitForSelector("#taskList .task-button");
    assert.equal(await installedPage.evaluate(() => window.samePairDocument), true);
    assert.equal(await installedPage.innerText("#pairFeedback"), "");
    assert.equal(installedPage.url(), link.origin + "/");
    assert.ok(await installedPage.evaluate(secret =>
      !JSON.stringify([history.state, localStorage]).includes(secret), link.hash.slice(1)));
    assert.equal(await installedPage.locator("#install").evaluate(button => button.hidden), true);
    await installedPage.reload();
    await installedPage.waitForSelector("#taskList .task-button");
    assert.equal(await installedPage.locator("#install").evaluate(button => button.hidden), true);
    await installedPage.close();

    await page.goto(link.origin);
    assert.equal(await page.locator("#install").evaluate(button => button.hidden), false);
    assert.equal(await page.isChecked("#rememberLink"), false);
    await page.fill("#link", "https://other.invalid/#" + "0".repeat(32));
    await page.click("#connect");
    await page.waitForSelector("#pairFeedback:not(:empty)");
    await page.fill("#link", link.href);
    await page.press("#link", "Enter");
    await page.waitForSelector("#taskList .task-button");
    assert.equal(page.url(), link.origin + "/");
    assert.equal(await page.evaluate(() => JSON.stringify(localStorage).includes(sessionStorage.getItem("clodagy-link"))), false);
    await page.waitForSelector('#saveLink:enabled[aria-checked="false"]', {state:"attached"});
    await reopenApp();
    assert.equal(await page.evaluate(async () => (await recentLinks()).length), 0);
    await page.check("#rememberLink");
    await page.fill("#link", link.href);
    await page.tap("#connect");
    await page.waitForSelector('#saveLink:enabled[aria-checked="true"]', {state:"attached"});
    await reopenApp();
    await page.waitForSelector("#recentList .line-button");
    assert.equal(await page.locator("#recentList .line-button").count(), 1);
    assert.equal(await page.innerText("#recentHost"), link.host);
    assert.ok(!(await page.content()).includes(link.hash.slice(1)));
    await layout(320, "light", 568);
    await layout(390, "dark");
    await shot("links-recentes");
    await page.tap("#recentList .line-button");
    await page.waitForSelector("#taskList .task-button");
    assert.equal(page.url(), link.origin + "/");
    assert.equal(await page.evaluate(async () => (await recentLinks()).length), 1);
    assert.equal(await page.evaluate(() => JSON.stringify(localStorage).includes(sessionStorage.getItem("clodagy-link"))), false);
    await go("dashboard");
    await page.tap('#saveLink[aria-checked="true"]');
    await page.waitForSelector('#saveLink:enabled[aria-checked="false"]');
    assert.equal(await page.evaluate(async () => (await recentLinks()).length), 0);
    await page.tap("#saveLink");
    await page.waitForSelector('#saveLink:enabled[aria-checked="true"]');
    await reopenApp();
    await page.tap("#recentList .forget-link");
    await page.waitForSelector("#recentLinks", {state:"hidden"});
    await page.fill("#link", link.href);
    await page.check("#rememberLink");
    await page.tap("#connect");
    await page.waitForSelector("#taskList .task-button");
    await page.waitForSelector('#saveLink:enabled[aria-checked="true"]', {state:"attached"});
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
    assert.equal(manifest.id, "/");
    assert.equal(manifest.scope, "/");
    assert.equal(manifest.start_url, "/?app=1");
    const appStart = new URL(manifest.start_url, link.origin);
    assert.equal(appStart.origin, link.origin);
    assert.equal(appStart.username, "");
    assert.equal(appStart.password, "");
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
    // Android resizes the viewport when the software keyboard opens.
    const shortDraft = "Revisar o cadastro da Oficina";
    for (const [width, height, theme, draft] of [
      [412, 556, "dark", shortDraft],
      [360, 496, "light", shortDraft],
      [320, 500, "dark", shortDraft + "\nValidar o formulário\nRevisar os avisos\nConferir o fluxo"],
    ]) {
      await page.fill("#teamMessage", draft);
      await layout(width, theme, height);
      await shot("teclado-" + width);
      for (const id of ["teamMessage", "teamSend"]) {
        const visible = await page.evaluate(id => {
          const el = document.getElementById(id);
          const r = el.getBoundingClientRect();
          const bottom = document.getElementById("mainNav").getBoundingClientRect().top;
          return r.bottom <= bottom && r.top >= 0 &&
            el.contains(document.elementFromPoint(r.x + r.width / 2, r.bottom - 3));
        }, id);
        assert.ok(visible, id + " encoberto com o teclado aberto em " + width + "×" + height);
      }
      assert.equal(await page.inputValue("#teamMessage"), draft);
    }
    await page.fill("#teamMessage", "");
    await layout(390, "dark");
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
    await page.evaluate(async () => {
      const worker = await navigator.serviceWorker.ready;
      if (typeof worker.getNotifications === "function") {
        for (const note of await worker.getNotifications()) note.close();
      }
    });
    await page.tap("#alerts");
    await page.waitForSelector('#alerts[aria-checked="true"]');
    await page.waitForSelector("#testAlert:not([hidden])");
    assert.equal(await page.evaluate(async () => {
      const worker = await navigator.serviceWorker.ready;
      return typeof worker.getNotifications === "function" ? (await worker.getNotifications()).length : 0;
    }), 0, "Ativar notificações não deve enviar um aviso de teste sozinho");
    await page.tap("#testAlert");
    async function waitNotice(matches, previous = []) {
      const end = Date.now() + 7500;
      do {
        const notes = await page.evaluate(async () => {
          const worker = await navigator.serviceWorker.ready;
          return (await worker.getNotifications()).map(({body, tag}) => ({body, tag}));
        });
        const found = notes.find(note => !previous.includes(note.tag) && matches(note.body));
        if (found) return found.tag;
        await page.waitForTimeout(100);
      } while (Date.now() < end);
      throw new Error("O navegador não registrou o aviso esperado: " + matches);
    }
    const testTag = await waitNotice(body => body === "Notificação de teste local. Toque para voltar ao painel.");
    assert.equal(await page.locator("body").getAttribute("data-section"), "dashboard");
    assert.match(testTag, /^clodagy-test-/);
    await page.evaluate(tag => navigator.serviceWorker.dispatchEvent(new MessageEvent("message", {
      data:{type:"notification", tag},
    })), testTag);
    await page.waitForSelector("#testAlertHint:has-text('Você continua no painel')");
    await page.evaluate(() => navigator.serviceWorker.dispatchEvent(new MessageEvent("message", {
      data:{type:"notification", tag:"clodagy-unknown", fallback:true},
    })));
    assert.equal(await page.locator("body").getAttribute("data-section"), "dashboard");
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
    await page.waitForSelector("#installHint:not([hidden])");
    assert.match(await page.innerText("#installHint"), /Adicionar à tela inicial/);
    const canceledPrompt = await page.evaluate(() => {
      Object.defineProperty(navigator, "userAgent", {configurable:true,
        value:"Mozilla/5.0 (Android 14; Mobile; rv:123.0) Gecko/123.0 Firefox/123.0"});
      const event = new Event("beforeinstallprompt", {cancelable:true});
      event.prompt = async () => {};
      event.userChoice = Promise.resolve({outcome:"dismissed"});
      window.dispatchEvent(event);
      return event.defaultPrevented;
    });
    assert.equal(canceledPrompt, true);
    await page.tap("#install");
    await page.waitForSelector("#installHint:has-text('Firefox para Android')");
    assert.match(await page.innerText("#installHint"), /Firefox para Android/);
    const acceptedPrompt = await page.evaluate(() => {
      const event = new Event("beforeinstallprompt", {cancelable:true});
      event.prompt = async () => { window.__installPromptCount = (window.__installPromptCount || 0) + 1; };
      event.userChoice = Promise.resolve({outcome:"accepted"});
      window.dispatchEvent(event);
      return event.defaultPrevented;
    });
    assert.equal(acceptedPrompt, true);
    await page.tap("#install");
    await page.waitForSelector("#installHint:has-text('Solicitação aceita')");
    assert.match(await page.innerText("#installHint"), /Solicitação aceita/);
    assert.equal(await page.evaluate(() => window.__installPromptCount), 1);
    await page.evaluate(() => window.dispatchEvent(new Event("appinstalled")));
    await page.waitForSelector("#install", {state:"hidden"});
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
    await waitNotice(body => body.includes("Decisão de equipe") || body.includes("atualizações"));
    assert.equal(requests.filter(r => r.op === "team_create").length, 2);
    assert.equal(requests.filter(r => r.op === "team_send").length, 2);
    assert.equal(requests.filter(r => r.op !== "snapshot").length, 4);
    // Reproduce a fast failure and subsequent recovery without invoking another CLI.
    await go("dashboard");
    await page.tap("#eco");
    await page.waitForSelector('#eco[aria-checked="true"]');
    await page.waitForTimeout(400);
    // Chrome Android can show an alert without acknowledging it in time.
    // Let the real worker display it but omit the reply port for this send.
    await page.evaluate(async () => {
      const worker = (await navigator.serviceWorker.ready).active;
      worker.postMessage = function(message) {
        delete this.postMessage;
        this.postMessage(message);
      };
    });
    let unacknowledged;
    for (const [pending, expected] of [
      ["failure","Falha em uma tarefa"], ["decision",null], ["failure","Falha em uma tarefa"],
      ["decision","Aprovação pendente"], [null,"Resposta concluída"]
    ]) {
      const previous = await page.evaluate(async () =>
        (await (await navigator.serviceWorker.ready).getNotifications()).map(note => note.tag));
      await page.route("**/api", async route => {
        const response = await route.fetch();
        const data = await response.json();
        const task = data.tasks.find(t => t.id === 1);
        Object.assign(task, {pending, attention:pending === "decision", completed:!pending, lastMessage:pending ? 3 : 4});
        await route.fulfill({response, json:data});
      }, {times:1});
      await page.tap("#refresh");
      if (!expected) {
        await page.waitForSelector("#alertHint:has-text('Este aviso não foi enviado')");
        assert.ok(await page.evaluate(tag => alertsOn && pref("alerts") &&
          notificationTargets.has(tag), unacknowledged));
        continue;
      }
      const tag = await waitNotice(body => body === expected, previous);
      if (!unacknowledged) {
        unacknowledged = tag;
        await page.waitForTimeout(1200);
        assert.ok(await page.evaluate(tag => alertsOn && pref("alerts") &&
          notificationTargets.has(tag), tag), "A falta de confirmação apagou o destino do aviso");
        // A separate, explicit delivery failure must not erase the first route.
        await page.evaluate(async () => {
          const worker = (await navigator.serviceWorker.ready).active;
          worker.postMessage = function(message, ports) {
            delete this.postMessage;
            ports[0].postMessage({ok:false});
          };
        });
      }
    }
    await context.clearPermissions();
    await page.waitForSelector('#alerts[aria-checked="false"]');
    assert.match(await page.innerText("#alertHint"), /A permissão mudou/);
    assert.equal(await page.locator("#testAlert").isVisible(), false);
    await context.grantPermissions(["notifications"], {origin:link.origin});
    await page.tap("#alerts");
    await page.waitForSelector('#alerts[aria-checked="true"]');
    await page.tap("#alerts");
    await page.waitForSelector('#alerts[aria-checked="false"]');
    await page.reload();
    await page.waitForSelector("#taskList .task-button");
    assert.equal(await page.evaluate(async () => (await caches.keys()).length), 0);
    assert.deepEqual(failures, []);
    await go("teams");
    await page.getByRole("button", {name:/Entrega local/}).tap();
    await page.waitForSelector("#teamMessages .inline-link");
    await layout(412, "dark", 556);
    const history = page.locator("#teamMessages");
    const distanceFromEnd = () => history.evaluate(e => e.scrollHeight - e.clientHeight - e.scrollTop);
    await history.evaluate(e => e.scrollTop = 0);
    assert.ok(await distanceFromEnd() > 48, "O histórico de teste precisa de rolagem");
    await Promise.all([
      page.waitForResponse(r => r.url().endsWith("/api")),
      page.tap("#refresh"),
    ]);
    await page.fill("#teamMessage", "Pergunta-33");
    assert.equal(await history.evaluate(e => e.scrollTop), 0, "A leitura foi interrompida");
    await page.tap("#teamSend");
    await history.getByText("Resposta direta", {exact:true}).waitFor();
    assert.ok(await distanceFromEnd() < 2, "A resposta ficou fora da conversa visível");
    assert.equal(requests.filter(r => r.op === "team_send").length, 3);
    await layout(390, "dark");
    // A refused mutation must never be replayed when the private route returns.
    const refusedSend = async route => {
      if (route.request().postDataJSON().op !== "team_send") return route.continue();
      await route.fulfill({status:403, body:"Conexão privada necessária"});
    };
    await page.route("**/api", refusedSend);
    const beforeSend = requests.length;
    await page.fill("#teamMessage", "Rascunho de teste");
    await page.tap("#teamSend");
    await page.waitForSelector("#retryConnection");
    await page.unroute("**/api", refusedSend);
    assert.equal(await page.isVisible("main"), false);
    assert.equal(await page.evaluate(async () => (await recentLinks()).length), 1);
    await page.tap("#retryConnection");
    await page.waitForSelector("#teamMessage");
    assert.equal(await page.inputValue("#teamMessage"), "Rascunho de teste");
    assert.doesNotMatch(await page.innerText("#teamFeedback"), /Enviando/);
    assert.deepEqual(requests.slice(beforeSend).filter(r => r.op !== "snapshot").map(r => r.op), ["team_send"]);
    await page.fill("#teamMessage", "");
    // Revoke the link while the board is open so stale DOM is checked without a reload.
    await page.tap("#teamBoard");
    await board.waitFor();
    await page.route("**/api", route => route.continue({headers:{
      ...route.request().headers(), authorization:"Bearer " + "0".repeat(32)
    }}), {times:1});
    await page.tap("#refresh");
    await page.waitForSelector("#pairFeedback:not(:empty)");
    await page.waitForFunction(async () => (await recentLinks()).length === 0);
    assert.equal(await page.evaluate(() => sessionStorage.getItem("clodagy-link")), null);
    assert.equal(await page.evaluate(() => sessionStorage.getItem("clodagy-notification-targets")), null);
    assert.equal(await page.locator("#teamReviewBody #teamEvidence").count(), 1);
    assert.equal(await page.isVisible("#retryConnection"), false);
    assert.equal(await page.evaluate(async () => (await recentLinks()).length), 0);
    assert.equal(await page.locator(".task-button").count(), 0);
    assert.equal(await board.locator("li").count(), 0);
    assert.ok(failures.includes("401 /api"));
    // A browser that denies persistent storage must still support manual pairing.
    await page.addInitScript(() => {
      Object.defineProperty(window, "indexedDB", {get() { throw new DOMException("Bloqueado", "SecurityError"); }});
      const write = Storage.prototype.setItem;
      Storage.prototype.setItem = function(key, value) {
        if (this === sessionStorage && key === "clodagy-link") throw new DOMException("Bloqueado", "SecurityError");
        return write.call(this, key, value);
      };
    });
    await page.reload();
    await page.waitForSelector("#rememberLink:disabled");
    await page.evaluate(() => { window.samePairDocument = true; });
    await page.route("**/api", route => route.fulfill({status:403, body:"Acesso negado"}), {times:1});
    const beforePairing = requests.length;
    await page.fill("#link", link.href);
    await page.press("#link", "Enter");
    await page.waitForSelector("#retryConnection");
    assert.match(await page.innerText("#pairFeedback"), /Tailscale/);
    assert.equal(await page.inputValue("#link"), "");
    assert.equal(await page.isVisible("main"), false);
    await layout(320, "light", 568);
    await shot("rede-privada");
    await page.waitForTimeout(1200);
    assert.deepEqual(requests.slice(beforePairing).map(r => r.op), ["snapshot"]);
    await page.tap("#retryConnection");
    await page.waitForSelector("#taskList .task-button");
    assert.equal(page.url(), link.origin + "/");
    assert.equal(await page.evaluate(() => window.samePairDocument), true);
    assert.equal(await page.evaluate(() => sessionStorage.getItem("clodagy-link")), null);
    assert.ok(requests.slice(beforePairing).every(r => r.op === "snapshot"));
    assert.equal(await page.innerText("#pairFeedback"), "");
    await page.reload();
    await page.waitForSelector("#pair");
    assert.equal(await page.inputValue("#link"), "");
    console.log("Pareamento, links recentes, PWA, instalação, notificações locais, tarefas, sala, quadro, fluxo, pendências, monitor e economia OK.");
  } catch (e) {
    await shot("falha");
    console.error(failures, (await page.locator("body").innerText()).slice(-740));
    throw e;
  } finally { await context.close(); }
}

(async () => {
  execFileSync(process.execPath, ["--test", path.join(__dirname, "../tests/notification_routing.test.cjs")],
    {stdio:"inherit"});
  if (process.env.CLODAGY_SW_TEST_ONLY === "1") {
    console.log("Service worker local e foco de notificações OK.");
    return;
  }
  await run();
})().catch(e => { console.error(e.message.replaceAll(link.hash, "#…"), e.stack?.split("\n").filter(l => l.includes("validate_mobile.cjs")).join("\n")); process.exitCode = 1; });
