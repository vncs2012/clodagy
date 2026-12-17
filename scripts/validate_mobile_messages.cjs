// Exercita os arquivos do painel com snapshots fictícios interceptados no Chromium.
"use strict";
const assert = require("node:assert/strict");
const fs = require("node:fs/promises");
const path = require("node:path");
const {chromium} = require("playwright");

const origin = "http://127.0.0.1:18393";
const token = "a".repeat(32);
const root = path.join(__dirname, "..", "assets");
const out = process.env.CLODAGY_TEST_OUT;
const longEvidence = "O formulário preservou as respostas anteriores quando o navegador perdeu a conexão durante o envio.";
const narrowTable = [
  "| Verificação | Evidência |",
  "| --- | --- |",
  `| **Cadastro** | ${longEvidence} |`,
  "| Escape | relatório \\| comprovante |",
  "| Código | `saída|estado` |",
].join("\n");
const wideTable = [
  "Verificação | Evidência | Resultado | Ambiente | Execução | Anexo",
  ":--- | --- | :---: | --- | ---: | ---",
  `Navegação | ${longEvidence} | Aprovado | Chromium | 23 | Captura final`,
  "Cadastro | Campos opcionais preservados | Aprovado | Simulação | 24 | Registro offline",
].join("\n");
const payload = "<img src=https://example.invalid/r onerror=alert(1)> [abrir](javascript:alert(1)) ![foto](https://example.invalid/i.png)";
const report = [
  "## Resultado dos testes",
  "**Cadastro** aprovado com _ressalvas_ e `status_code` registrado.",
  narrowTable,
  "- Conferiu a página\n- Conferiu a recuperação",
  "> Resultado reproduzível",
  "```text\n| isso | continua | código |\n| --- | --- | --- |\n```",
  payload,
  "Fim do relatório.  ",
].join("\n\n");
const plain = "Registro_normal com C:\\pasta e a | b\n  Dois espaços de indentação\n\nTerceira linha.";
const time = 1760000000;
const messages = [
  {author: "Você", text: "Confira a entrega *literalmente*.", user: true, time},
  {author: "Codex CLI", text: plain, time},
  {author: "Codex CLI", text: report, time},
];
const child = {id: "qa", name: "QA", task: "Revisar o formulário", status: "Em andamento"};
const instruction = {kind: "Instrução", text: "Verifique os cenários em tela estreita.", time};
const activity = {kind: "Comando", status: "Concluído", text: "echo '**atividade**'"};
const parent = {id: 1, name: "Cadastro", project: "Oficina", profile: "Codex CLI", status: "Em andamento", group: "Abertas"};
const team = {
  id: "room:8", taskId: 8, kind: "room", name: "Oficina em equipe", project: "Oficina",
  status: "Em andamento", progress: {completed: 0, total: 1},
  messages: [{name: "Implementação", taskId: 1, speaker: "member", text: narrowTable, time}],
  composer: {allowed: true},
};

async function run(browser) {
  const context = await browser.newContext({
    viewport: {width: 320, height: 650}, locale: "pt-BR", colorScheme: "dark", isMobile: true,
    hasTouch: true, serviceWorkers: "block",
  });
  const page = await context.newPage();
  page.setDefaultTimeout(5000);
  const failures = [];
  page.on("pageerror", (error) => failures.push(error.message));
  const assets = new Map([
    ["/", ["remote/index.html", "text/html; charset=utf-8"]],
    ["/painel.js", ["remote/painel.js", "text/javascript; charset=utf-8"]],
    ["/mobile.js", ["remote/mobile.js", "text/javascript; charset=utf-8"]],
    ["/painel.css", ["remote/painel.css", "text/css; charset=utf-8"]],
    ["/manifest.webmanifest", ["remote/manifest.webmanifest", "application/manifest+json"]],
    ["/clodagy.png", ["clodagy.png", "image/png"]],
  ]);
  const csp = "default-src 'none'; script-src 'self'; style-src 'self'; manifest-src 'self'; worker-src 'self'; " +
    "connect-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";
  let phase = 0;
  const childText = "\r\n## Evidências de QA\n\n" + wideTable + "\n\nRelatório terminado.  \n";
  const mainStream = "**Cadastro em execução**\n\n" + wideTable;
  const mainFinal = "## Cadastro concluído\n\n" + wideTable;
  await context.route("**/*", async (route) => {
    const req = route.request();
    const url = new URL(req.url());
    if (url.origin !== origin || !["/api", ...assets.keys()].includes(url.pathname)) {
      failures.push("Solicitação inesperada " + url.href);
      return route.abort();
    }
    if (url.pathname !== "/api") {
      const [file, contentType] = assets.get(url.pathname);
      return route.fulfill({body: await fs.readFile(path.join(root, file)), contentType, headers: {
        "content-security-policy": csp, "cache-control": "no-store",
      }});
    }
    assert.equal(req.headers().authorization, "Bearer " + token);
    const request = req.postDataJSON();
    assert.equal(request.op, "snapshot");
    const data = {tasks: [parent], detail: null};
    if (request.teams) data.teams = [team];
    if (request.team === team.id) data.team = team;
    if (request.task === parent.id) {
      data.detail = {...parent, children: [child], activities: [activity], child: null,
        messages: phase ? [...messages, {author: "Codex CLI", text: mainFinal, time}] : messages,
        stream: phase ? null : mainStream};
      if (request.child === child.id) {
        const done = phase > 1;
        data.detail.child = {...child, status: done ? "Concluído" : "Em andamento",
          entries: done ? [instruction, activity, {kind: "Resposta", text: childText, time}] : [instruction, activity],
          preview: done ? "" : childText, result: done ? childText.trim() : ""};
      }
    }
    return route.fulfill({json: data, headers: {"cache-control": "no-store"}});
  });

  async function copy(message, expected) {
    await message.getByRole("button", {name: "Copiar mensagem inteira"}).tap();
    await message.getByText("Mensagem copiada.", {exact: true}).waitFor();
    assert.equal(await page.locator(".message-copy-source").count(), 0);
    // O toque escreve com as permissões padrão. Só a leitura de teste é concedida.
    await context.grantPermissions(["clipboard-read"], {origin});
    try {
      assert.equal(await page.evaluate(() => navigator.clipboard.readText()), expected);
    } finally {
      await context.clearPermissions();
    }
  }
  async function shot(name) {
    if (out) await page.screenshot({path: path.join(out, name + ".png")});
  }
  async function checkLayout(pane, table, overflow) {
    await table.scrollIntoViewIfNeeded();
    const layout = await table.evaluate((node, selector) => {
      const pane = document.querySelector(selector);
      const evidence = node.querySelector("td.evidence");
      const text = document.createRange();
      text.selectNodeContents(evidence);
      return {
        pageWidth: document.documentElement.scrollWidth,
        viewport: innerWidth,
        paneWidth: pane.clientWidth,
        paneContent: pane.scrollWidth,
        tableWidth: node.clientWidth,
        tableContent: node.scrollWidth,
        evidenceLines: text.getClientRects().length,
      };
    }, pane);
    assert.equal(layout.pageWidth, layout.viewport, JSON.stringify(layout));
    assert.equal(layout.paneContent, layout.paneWidth, JSON.stringify(layout));
    assert.equal(layout.tableContent > layout.tableWidth, overflow, JSON.stringify(layout));
    assert.ok(layout.evidenceLines > 1, "As evidências longas devem quebrar em linhas");
    if (overflow) {
      await table.focus();
      await page.keyboard.press("End");
      await page.keyboard.press("ArrowRight");
      await page.waitForFunction(() => document.activeElement.scrollLeft > 0);
      await table.evaluate((node) => { node.scrollLeft = 0; });
    }
  }

  try {
    await page.goto(origin + "/#" + token);
    await page.getByRole("button", {name: /Cadastro/}).tap();
    const message = page.locator("#messages .message").filter({hasText: "Resultado dos testes"});
    await message.getByRole("heading", {name: "Resultado dos testes"}).waitFor();
    const original = page.locator("#messages .message-content").nth(1);
    assert.equal(await original.textContent(), plain);
    assert.equal(await page.locator("#messages .user em").count(), 0);
    assert.equal(await message.locator(".message-content em").textContent(), "ressalvas");
    assert.equal(await message.getByRole("listitem").count(), 2);
    assert.equal(await message.locator("blockquote").textContent(), "Resultado reproduzível");
    assert.equal(await message.locator("pre code").textContent(), "| isso | continua | código |\n| --- | --- | --- |");
    assert.equal(await message.getByRole("table").count(), 1);
    assert.deepEqual(await message.getByRole("columnheader").allTextContents(), ["Verificação", "Evidência"]);
    assert.deepEqual(await message.locator("tbody td.evidence").allTextContents(), [longEvidence, "relatório | comprovante", "saída|estado"]);
    assert.ok((await message.textContent()).includes(payload));
    assert.equal(await message.locator("img,a,script,iframe").count(), 0);
    await checkLayout("#messageArea", message.getByRole("region", {name: "Tabela da mensagem"}), false);
    await message.evaluate((node) => node.scrollIntoView({block: "start"}));
    await shot("resposta-principal-320-escuro");
    await copy(message, report);

    const stream = page.locator("#stream .message");
    await stream.getByText("Cadastro em execução").waitFor();
    await checkLayout("#messageArea", stream.getByRole("region", {name: "Tabela da mensagem"}), true);
    await copy(stream, mainStream);
    phase = 1;
    await page.getByRole("heading", {name: "Cadastro concluído"}).waitFor();
    assert.equal(await stream.count(), 0);

    await page.locator("#teamTab").tap();
    await page.getByRole("button", {name: /^QA/}).tap();
    const childPane = page.locator("#child");
    await childPane.getByText("Resposta em andamento").waitFor();
    assert.equal(await childPane.locator(".child-entry strong").count(), 0);
    const childTable = childPane.getByRole("region", {name: "Tabela da mensagem"});
    await checkLayout(".subagents", childTable, true);
    await shot("subagente-320-ao-vivo");
    await copy(childPane.locator(".message").filter({hasText: "Resposta em andamento"}), childText);
    phase = 2;
    await childPane.getByText("Resposta", {exact: true}).waitFor();
    assert.equal(await childPane.getByRole("table").count(), 1);
    assert.equal(await childPane.getByText("Resultado informado").count(), 0);
    assert.equal(await childPane.getByText("Resposta em andamento").count(), 0);
    await page.emulateMedia({colorScheme: "light"});
    await page.setViewportSize({width: 390, height: 760});
    await checkLayout(".subagents", childTable, true);
    await shot("subagente-390-claro");
    await copy(childPane.locator(".message").filter({hasText: "Evidências de QA"}), childText);

    await page.locator("#back").tap();
    await page.locator('[data-page="teams"]').tap();
    await page.getByRole("button", {name: /Oficina em equipe/}).tap();
    const teamMessage = page.locator("#teamMessages .message");
    await teamMessage.getByRole("table").waitFor();
    await copy(teamMessage, narrowTable);
    await teamMessage.getByRole("button", {name: "Abrir conversa de Implementação"}).tap();
    await page.getByRole("heading", {name: "Cadastro", exact: true}).waitFor();
    assert.deepEqual(failures, []);
  } catch (error) {
    await shot("falha-mensagens");
    throw error;
  } finally {
    await context.close();
  }
}

(async () => {
  if (out) await fs.mkdir(out, {recursive: true});
  const browser = await chromium.launch({args: ["--disable-background-networking", "--disable-component-update"]});
  try { await run(browser); } finally { await browser.close(); }
  console.log("Tabelas, cópia integral e formatação segura verificadas na conversa principal, na transmissão, no subagente e na equipe.");
})().catch((error) => { console.error(error); process.exitCode = 1; });
