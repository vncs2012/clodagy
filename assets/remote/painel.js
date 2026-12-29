"use strict";

const byId = (id) => document.getElementById(id);
const ui = Object.fromEntries([
  "connection", "taskList", "listFeedback", "empty", "conversation", "back", "minimize", "taskMeta",
  "taskName", "taskStatus", "finishTask", "taskFeedback", "approval", "messageArea", "messages", "stream",
  "composer", "message", "send", "actionFeedback", "children", "child", "activity",
  "activities", "workspace", "chatTab", "teamTab", "newConversation", "newDialog", "newForm",
  "newProject", "newAgent", "newName", "create", "cancelCreate", "createFeedback",
  "minimizedTray", "minimizedTasks", "mainNav", "refresh", "filter", "tasks", "pane", "teams", "pending",
  "dashboard", "pendingList", "pendingCount", "runningTotal", "attentionTotal", "runningLink", "pendingLink",
  "teamList", "teamIndex", "teamView", "teamHead", "teamChat", "teamFlow", "flow", "steps", "graph",
  "teamBoard", "teamBoardPane", "teamBoardList",
  "teamControlJump", "teamDecisions", "teamBatch", "teamBatchDetail", "teamBatchAction", "teamDecisionStatus",
  "teamDecisionDialog", "teamDecisionForm", "teamDecisionTitle", "teamReviewBody", "teamDecisionContent", "teamDecisionError",
  "teamEvidence", "teamEvidenceField", "teamEvidenceCount", "teamDecisionChoices", "closeTeamDecision",
  "teamsBack", "teamThread", "teamMessages", "teamComposer", "teamMessage", "teamFeedback", "teamSend",
  "newRoom", "roomDialog", "roomForm", "template", "roles", "roomProject", "coordinator", "roomName",
  "roomError", "createRoom", "closeRoom", "computer", "eco", "ecoHint", "alerts", "alertHint", "install",
  "testAlert", "testAlertHint", "installHint", "pair", "link", "pairFeedback", "retryConnection", "rememberLink", "rememberHint", "saveLink", "saveLinkHint",
  "recentLinks", "recentHost", "recentList"
].map((id) => [id, byId(id)]));

let token;
let linkVerified = false;
let saveAfterPairing = false;
let connectionRejected = false;
let pairingPending = false;
let sessionGeneration = 0;
const fragment = location.hash.slice(1);
saveAfterPairing = history.state?.saveLink === true;
// Some Android launchers report browser display mode even for an installed app.
// This marker only controls the install affordance for this history entry.
const appLaunch = location.search === "?app=1" || history.state?.appLaunch === true;
if (fragment || saveAfterPairing || appLaunch) {
  history.replaceState(appLaunch ? {appLaunch} : null, "", location.pathname);
}
try {
  if (fragment) {
    if (/^[a-f0-9]{32}$/.test(fragment)) sessionStorage.setItem("clodagy-link", fragment);
    else sessionStorage.removeItem("clodagy-link");
  }
  token = sessionStorage.getItem("clodagy-link");
} catch {
  token = /^[a-f0-9]{32}$/.test(fragment) ? fragment : null;
}

let selected = null;
let selectedChild = null;
let snapshot = null;
let online = false;
let polling = false;
let posting = false;
let feedback = null;
let creation = null;
let createError = "";
let taskIndex = new Map();
const drafts = new Map();
const views = new WeakMap();
const minimized = new Map();
const minimizedKey = "clodagy-minimized";
try {
  const saved = JSON.parse(sessionStorage.getItem(minimizedKey) || "[]");
  if (Array.isArray(saved)) {
    for (const id of saved) if (Number.isSafeInteger(id) && id > 0) minimized.set(id, null);
  }
} catch {}

function element(tag, text, type) {
  const node = document.createElement(tag);
  if (text != null) node.textContent = text;
  if (type) node.className = type;
  return node;
}

function button(text, handler, type) {
  const node = element("button", text, type);
  node.type = "button";
  node.addEventListener("click", handler);
  return node;
}

function replaceIfChanged(node, data, render) {
  const signature = JSON.stringify(data);
  if (views.get(node) === signature) return;
  views.set(node, signature);
  node.replaceChildren(...render(data));
}

function connected(state, text) {
  online = state === "live";
  if (!online) {
    clearTeamBoard();
    expireTeamReview("A conexão caiu. Abra a decisão novamente quando o painel estiver ao vivo.");
  }
  ui.connection.dataset.state = state;
  ui.connection.textContent = text;
  updateActions();
}

// The server spaces mutations by 250 ms. Space rapid taps before sending,
// without ever retrying a mutation whose outcome might be unknown.
let nextAction = 0;
async function api(request, canSend = null) {
  const change = request.op !== "snapshot";
  const session = token;
  const generation = sessionGeneration;
  const interrupted = () => {
    const error = new Error("A sessão mudou. Tente novamente.");
    error.staleSession = true;
    return error;
  };
  if (change && nextAction > performance.now()) {
    await new Promise(resolve => setTimeout(resolve, nextAction - performance.now()));
    if (!session || token !== session || generation !== sessionGeneration) throw interrupted();
  }
  if (canSend && !canSend()) throw new Error("Decisão indisponível");
  let response;
  try {
    response = await fetch("/api", {
      method: "POST",
      credentials: "omit",
      cache: "no-store",
      headers: { "Content-Type": "application/json", "Authorization": "Bearer " + token },
      body: JSON.stringify(request),
      signal: AbortSignal.timeout(5500)
    });
  } catch (error) {
    if (token !== session || generation !== sessionGeneration) throw interrupted();
    throw error;
  }
  if (change) nextAction = performance.now() + 265;
  let data;
  try { data = await response.json(); } catch {}
  if (!session || token !== session || generation !== sessionGeneration) throw interrupted();
  if (!response.ok) {
    const error = new Error(data?.error || (response.status === 403
      ? "A conexão privada foi recusada." : "O Clodagy recusou a solicitação."));
    error.status = response.status;
    throw error;
  }
  if (!data || typeof data !== "object" || Array.isArray(data)) throw new Error("Resposta inválida do Clodagy.");
  return data;
}

function selectTask(id) {
  if (selected !== null) drafts.set(selected, ui.message.value);
  if (id !== null && taskIndex.get(id)?.room && !taskIndex.get(id).attention) {
    openTeam("room:" + id);
    return;
  }
  if (id !== null && teamId) {
    closeTeamReview(false);
    clearTeamBoard();
  }
  const parked = minimized.get(id);
  if (minimized.delete(id)) saveMinimized();
  selected = id;
  selectedChild = parked?.child ?? null;
  snapshot = null;
  feedback = null;
  showTeam(parked?.team ?? false);
  ui.message.value = drafts.get(id) || "";
  renderShell();
  ui.messageArea.scrollTop = 0;
  ui.conversation.hidden = true;
  ui.empty.hidden = false;
  ui.empty.textContent = id === null ? "Selecione uma tarefa para acompanhar a conversa." : "Carregando conversa…";
  updateActions();
  refresh();
}

function showTeam(show) {
  ui.workspace.classList.toggle("show-team", show);
  ui.chatTab.setAttribute("aria-pressed", String(!show));
  ui.teamTab.setAttribute("aria-pressed", String(show));
}

function taskState(item) {
  if (item.attention) return "decision";
  if (item.pending === "failure") return "failed";
  if (item.running) return "running";
  if (item.completed) return "completed";
  return item.group === "Finalizadas" ? "finished" : "open";
}

function tasks(items) {
  taskIndex = new Map(items.map((item) => [item.id, item]));
  renderMinimized();
  filterTasks();
}

function filterTasks() {
  const query = normalize(ui.filter.value);
  const visible = [...taskIndex.values()].filter((t) =>
    (!runningOnly || t.running) && normalize([t.name, t.project, t.profile].join(" ")).includes(query));
  replaceIfChanged(ui.taskList, [visible, selected, runningOnly, query], ([items, current]) => {
    if (!items.length) return [placeholder("task", query || runningOnly ? "Nenhuma tarefa encontrada" : "Nenhuma tarefa disponível",
      query || runningOnly ? "Tente outro filtro." : "Comece uma nova conversa para criar sua primeira tarefa.")];
    let group;
    let rows;
    const sections = [];
    for (const item of items) {
      if (group !== item.group) {
        group = item.group;
        const section = element("section", null, "task-section");
        rows = element("div", null, "task-rows");
        section.append(element("h2", group, "task-group"), rows);
        sections.push(section);
      }
      const row = element("div", null, "task-row");
      const open = button(null, () => selectTask(item.id), "task-button");
      open.setAttribute("aria-current", String(current === item.id));
      const copy = element("span", null, "task-copy");
      copy.append(element("span", item.name, "task-title"), element("span", item.project, "task-project"));
      const label = item.room && !item.attention && !item.running && !item.pending && item.finishAction !== false
        ? "Sala de equipe" : item.status;
      const state = element("span", label, "task-list-state");
      state.title = label;
      state.dataset.state = taskState(item);
      const chevron = element("span", null, "task-chevron");
      chevron.setAttribute("aria-hidden", "true");
      open.append(copy, state, chevron);
      row.append(open);
      if (item.finishAction === true) {
        const finish = button("Finalizar", () => submit({op: "set_finished", task: item.id, finished: true}, true), "task-row-finish");
        finish.setAttribute("aria-label", `Finalizar tarefa ${item.name}`);
        finish.title = "Finalizar tarefa";
        finish.replaceChildren(icon("check"));
        finish.disabled = posting || !online;
        row.append(finish);
      }
      rows.append(row);
    }
    return sections;
  });
}

function saveMinimized() {
  try { sessionStorage.setItem(minimizedKey, JSON.stringify([...minimized.keys()])); } catch {}
  renderMinimized();
}

function renderMinimized() {
  const entries = [...minimized.keys()].flatMap((id) => {
    const item = taskIndex.get(id);
    return item ? [{id, name: item.name, state: taskState(item), attention: item.attention}] : [];
  });
  ui.minimizedTray.hidden = !entries.length;
  replaceIfChanged(ui.minimizedTasks, entries, (tasks) => tasks.map((task) => {
    const row = element("li");
    const open = button(task.name, () => selectTask(task.id), "restore-task");
    open.title = task.name;
    open.dataset.state = task.state;
    open.classList.toggle("attention", task.attention);
    if (task.attention) open.setAttribute("aria-label", `${task.name}, aguardando decisão`);
    const remove = button("×", () => {
      minimized.delete(task.id);
      saveMinimized();
    }, "remove-minimized");
    remove.setAttribute("aria-label", `Retirar ${task.name} da barra`);
    row.append(open, remove);
    return row;
  }));
}

function minimizeTask() {
  if (!snapshot || selected === null || posting) return;
  minimized.set(selected, {child: selectedChild, team: ui.workspace.classList.contains("show-team")});
  switchPage("tasks");
  saveMinimized();
  ui.minimizedTasks.lastElementChild?.querySelector(".restore-task")?.focus();
}

function option(value, label) {
  const node = element("option", label);
  node.value = value;
  return node;
}

function updateCreationChoices(reset = false) {
  const project = reset ? "" : ui.newProject.value;
  const agent = reset ? creation.defaultAgent : ui.newAgent.value || creation.defaultAgent;
  replaceIfChanged(ui.newProject, creation.projects, (projects) => [
    option("", "Sem projeto"),
    ...projects.map((item) => option(item.id, item.name))
  ]);
  replaceIfChanged(ui.newAgent, creation.agents, (agents) =>
    agents.map((item) => option(item.id, item.name)));
  const selectedProject = creation.projects.some((item) => String(item.id) === project) ? project : "";
  const selectedAgent = creation.agents.some((item) => item.id === agent) ? agent : creation.agents[0]?.id || "";
  if (ui.newProject.value !== selectedProject) ui.newProject.value = selectedProject;
  if (ui.newAgent.value !== selectedAgent) ui.newAgent.value = selectedAgent;
}

function timeLabel(value) {
  if (!Number.isFinite(value)) return null;
  const date = new Date(value * 1000);
  const time = element("time", date.toLocaleTimeString([], {hour: "2-digit", minute: "2-digit"}));
  time.dateTime = date.toISOString();
  return time;
}

// Trabalha apenas com nós de texto e elementos conhecidos. HTML, links e
// imagens da mensagem continuam como texto, sem executar código nem carregar URLs.
const messageInlineMarks = new RegExp([
  /\\(?<escape>[\\`*_~|])/,
  /(?<!`)(?<ticks>`+)(?<code>[^`\n]+)\k<ticks>(?!`)/,
  /\*\*(?<strong>[^*\n]+)\*\*/,
  /(?<![\p{L}\p{N}_])__(?<bold>[^_\n]+)__(?![\p{L}\p{N}_])/,
  /(?<!\*)\*(?<em>[^*\n]+)\*(?!\*)/,
  /(?<![\p{L}\p{N}_])_(?<italic>[^_\n]+)_(?![\p{L}\p{N}_])/,
  /~~(?<del>[^~\n]+)~~/,
].map((mark) => mark.source).join("|"), "gu");

function appendMessageInline(node, text) {
  let start = 0;
  for (const mark of text.matchAll(messageInlineMarks)) {
    const {escape, code, strong, bold, em, italic, del} = mark.groups;
    const value = strong ?? bold ?? em ?? italic ?? del;
    node.append(text.slice(start, mark.index));
    if (escape) node.append(escape);
    else if (code) node.append(element("code", code));
    else if (value.trim() === value) {
      node.append(element(strong || bold ? "strong" : em || italic ? "em" : "del", value));
    } else node.append(mark[0]);
    start = mark.index + mark[0].length;
  }
  node.append(text.slice(start));
  return node;
}

function tableCells(line) {
  const text = line.trim();
  const cells = [];
  let start = 0;
  // Pipes escapados ou dentro de código inline fazem parte da mesma célula.
  for (const match of text.matchAll(/\\[\\|`]|(?<!`)(`+)[^`\n]+\1(?!`)|\|/g)) {
    if (match[0] !== "|") continue;
    if (match.index > 0) cells.push(text.slice(start, match.index).trim());
    start = match.index + 1;
  }
  if (start && start < text.length) cells.push(text.slice(start).trim());
  return cells;
}

function messageTable(lines, index) {
  const rule = lines[index + 1];
  if (!rule || !/^[\s|:-]+$/.test(rule)) return null;
  const align = tableCells(rule);
  if (!align.length || !align.every((cell) => /^:?-{3,}:?$/.test(cell))) return null;
  const titles = tableCells(lines[index]);
  if (titles.length !== align.length) return null;

  const wrap = element("div", null, "message-table");
  wrap.tabIndex = 0;
  wrap.setAttribute("role", "region");
  wrap.setAttribute("aria-label", "Tabela da mensagem");
  const table = element("table");
  const evidence = new Set();
  const row = (values, title = false) => {
    const tr = element("tr");
    values.forEach((value, column) => {
      const cell = appendMessageInline(element(title ? "th" : "td"), value);
      if (title) {
        cell.scope = "col";
        if (/^(evid[êe]ncias?|evidence)\b/i.test(cell.textContent)) evidence.add(column);
      }
      cell.classList.toggle("evidence", evidence.has(column));
      if (align[column].endsWith(":")) cell.dataset.align = align[column].startsWith(":") ? "center" : "right";
      tr.append(cell);
    });
    return tr;
  };
  table.createTHead().append(row(titles, true));
  const body = table.createTBody();
  let next = index + 2;
  while (next < lines.length) {
    const cells = tableCells(lines[next]);
    if (cells.length !== titles.length) break;
    body.append(row(cells));
    next++;
  }
  wrap.append(table);
  return {node: wrap, next};
}

const messageListItem = (line) => line.match(/^ {0,3}(?:[-+*]|(\d{1,9})[.)])[ \t]+(\S.*)$/);

function messageContent(text, plain) {
  const body = element("div", null, "message-content");
  if (plain) {
    body.append(element("p", text));
    return body;
  }
  const lines = text.split(/\r\n?|\n/);
  let prose = [];
  const flush = () => {
    const paragraph = prose.join("\n").replace(/^\n+|\n+$/g, "");
    if (paragraph) body.append(appendMessageInline(element("p"), paragraph));
    prose = [];
  };
  for (let index = 0; index < lines.length;) {
    const line = lines[index];
    const fence = line.match(/^ {0,3}(`{3,}|~{3,})(.*)$/);
    const heading = line.match(/^ {0,3}(#{1,6})[ \t]+(.+)$/);
    const listItem = messageListItem(line);
    const table = messageTable(lines, index);
    if (fence && (fence[1][0] === "~" || !fence[2].includes("`"))) {
      flush();
      const code = [];
      const close = new RegExp("^ {0,3}" + fence[1][0] + "{" + fence[1].length + ",}[ \\t]*$");
      while (++index < lines.length && !close.test(lines[index])) code.push(lines[index]);
      const pre = element("pre");
      pre.append(element("code", code.join("\n")));
      body.append(pre);
      index++;
    } else if (table) {
      flush();
      body.append(table.node);
      index = table.next;
    } else if (heading) {
      flush();
      body.append(appendMessageInline(element("h" + Math.min(heading[1].length + 2, 6)), heading[2]));
      index++;
    } else if (listItem) {
      flush();
      const ordered = listItem[1] !== undefined;
      const list = element(ordered ? "ol" : "ul");
      if (ordered) list.start = Number(listItem[1]);
      let item = listItem;
      while (item && (item[1] !== undefined) === ordered) {
        list.append(appendMessageInline(element("li"), item[2]));
        index++;
        item = index < lines.length ? messageListItem(lines[index]) : null;
      }
      body.append(list);
    } else if (/^ {0,3}>/.test(line)) {
      flush();
      const quote = [];
      while (index < lines.length && /^ {0,3}>/.test(lines[index])) {
        quote.push(lines[index++].replace(/^ {0,3}>[ \t]?/, ""));
      }
      body.append(appendMessageInline(element("blockquote"), quote.join("\n")));
    } else {
      prose.push(line);
      index++;
    }
  }
  flush();
  return body;
}

async function copyMessage(text) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    const focus = document.activeElement;
    const field = element("textarea", null, "message-copy-source");
    field.value = text;
    field.readOnly = true;
    field.tabIndex = -1;
    field.addEventListener("copy", (event) => {
      if (!event.clipboardData) return;
      event.clipboardData.setData("text/plain", text);
      event.preventDefault();
    });
    document.body.append(field);
    try {
      // Alguns navegadores permitem copiar a seleção durante o toque.
      field.select();
      return document.execCommand("copy");
    } catch {
      return false;
    } finally {
      field.remove();
      focus?.focus({preventScroll: true});
    }
  }
}

function bubble(message) {
  const node = element("article", null, message.user ? "message user" : "message");
  const text = message.text ?? "";
  const header = element("header");
  header.append(element("span", message.author, "message-author"));
  const time = timeLabel(message.time);
  if (time) header.append(time);
  if (text) {
    const status = element("span", null, "message-copy-status");
    status.setAttribute("role", "status");
    const copy = button("Copiar", async () => {
      status.textContent = "";
      status.textContent = await copyMessage(text) ? "Mensagem copiada." : "Não foi possível copiar a mensagem.";
    }, "message-copy");
    copy.setAttribute("aria-label", "Copiar mensagem inteira");
    header.append(copy, status);
  }
  node.append(header, messageContent(text, message.user));
  if (message.attachments) node.append(element("p", String(message.attachments) + " anexo(s) no computador", "meta"));
  return node;
}

function approvals(approval, folderTrust, id) {
  replaceIfChanged(ui.approval, [approval, folderTrust, id], ([approval, folderTrust, id]) => {
    if (folderTrust) {
      const box = element("section", null, "approval");
      const path = element("pre", folderTrust.path);
      path.dir = "ltr";
      const choices = element("div", null, "choices");
      choices.append(button("Autorizar pasta", () => submit({
        op: "trust_claude", task: id, confirmation: folderTrust.confirmation
      }), "primary"));
      box.append(element("h3", "Confiar nesta pasta?"), path,
        element("p", folderTrust.description), choices);
      return [box];
    }
    if (!approval) return [];
    const box = element("section", null, "approval");
    box.append(element("h3", "Sua aprovação"), element("p", approval.description));
    if (approval.detail) {
      const detail = element("details");
      detail.append(element("summary", "Ver pedido completo"), element("pre", approval.detail));
      box.append(detail);
    }
    const choices = element("div", null, "choices");
    for (const [choice, text] of approval.choices) {
      choices.append(button(text, () => submit({op: "decide", task: id, approval: approval.id, choice})));
    }
    box.append(choices);
    return [box];
  });
}

function entries(items, conversation = false) {
  if (!items.length) return [element("p", "Nenhuma atividade nesta conversa.", "meta")];
  return items.map((item) => {
    if (conversation && !item.status) {
      return bubble({author: item.kind, user: item.kind === "Instrução", text: item.text, time: item.time});
    }
    const row = element("article", null, "child-entry");
    const heading = element("div", item.kind + (item.status ? " · " + item.status : ""), "meta");
    const time = timeLabel(item.time);
    if (time) heading.append(" · ", time);
    row.append(heading, element("p", item.text, "child-text"));
    return row;
  });
}

function childHeading(child, titleTag) {
  const heading = [element(titleTag, child.name, "child-name")];
  if (child.task && child.task !== child.name) {
    heading.push(element("span", child.task, "child-summary meta"));
  }
  heading.push(element("span", child.status, "meta"));
  return heading;
}

function subagents(detail) {
  ui.teamTab.textContent = detail.children.length ? "Subagentes (" + detail.children.length + ")" : "Subagentes";
  replaceIfChanged(ui.children, [detail.children, selectedChild], ([items, current]) => {
    if (!items.length) return [element("p", "Nenhum subagente nesta sessão.", "meta")];
    return items.map((item) => {
      const row = button(null, () => {
        if (item.taskId != null) return selectTask(item.taskId);
        selectedChild = selectedChild === item.id ? null : item.id;
        refresh();
      }, "child-button");
      row.setAttribute("aria-current", String(current !== null && current === item.id));
      row.append(...childHeading(item, "span"));
      if (item.activity) row.append(element("span", item.activity, "meta"));
      return row;
    });
  });
  replaceIfChanged(ui.child, detail.child, (child) => {
    if (!child) return [];
    const heading = element("header", null, "child-heading");
    heading.append(...childHeading(child, "h4"));
    const transcript = new Set(child.entries.filter((entry) => !entry.status).map((entry) => entry.text.trim()));
    const updates = [];
    for (const [author, text] of [["Resposta em andamento", child.preview], ["Resultado informado", child.result]]) {
      const key = text.trim();
      if (!key || transcript.has(key)) continue;
      transcript.add(key);
      updates.push(bubble({author, text}));
    }
    const history = child.entries.length || !updates.length ? entries(child.entries, true) : [];
    return [heading, ...history, ...updates];
  });
  ui.activity.hidden = !detail.activities.length;
  replaceIfChanged(ui.activities, detail.activities, entries);
}

function detailView(detail) {
  snapshot = detail;
  ui.empty.hidden = !!detail;
  ui.conversation.hidden = !detail;
  if (!detail) {
    if (selected !== null) ui.empty.textContent = "Esta tarefa não está mais disponível.";
    return;
  }
  ui.taskMeta.textContent = detail.project + " · " + detail.profile;
  ui.taskName.textContent = detail.name;
  ui.taskStatus.textContent = detail.folderTrust ? "Autorize a pasta" : detail.status;
  ui.taskStatus.dataset.state = detail.approval || detail.folderTrust ? "decision"
    : taskIndex.has(detail.id) ? taskState(taskIndex.get(detail.id)) : "open";
  const pane = ui.messageArea;
  const atBottom = pane.dataset.task !== String(detail.id) || pane.scrollTop + pane.clientHeight >= pane.scrollHeight - 48;
  pane.dataset.task = String(detail.id);
  approvals(detail.approval, detail.folderTrust, detail.id);
  replaceIfChanged(ui.messages, detail.messages, (messages) => {
    return messages.length ? messages.map(bubble) : [element("p", "Aguardando mensagens.", "empty")];
  });
  replaceIfChanged(ui.stream, detail.stream, (stream) => {
    return stream ? [bubble({author: detail.profile, text: stream})] : [];
  });
  subagents(detail);
  updateActions();
  if (atBottom) pane.scrollTop = pane.scrollHeight;
}

function updateActions() {
  updateTeamActions();
  for (const choice of ui.approval.querySelectorAll("button")) choice.disabled = posting || !online;
  for (const finish of ui.taskList.querySelectorAll(".task-row-finish")) finish.disabled = posting || !online;
  ui.send.disabled = posting || !online || !snapshot || !!snapshot.inputBlocked || !ui.message.value.trim();
  ui.minimize.disabled = posting || !snapshot;
  const finishAction = snapshot?.finishAction;
  ui.finishTask.hidden = typeof finishAction !== "boolean";
  ui.finishTask.disabled = posting || !online;
  ui.finishTask.textContent = finishAction === false ? "Reabrir tarefa" : "Finalizar tarefa";
  const listFeedback = feedback?.fromList ? feedback : null;
  ui.listFeedback.textContent = listFeedback?.text || "";
  ui.listFeedback.dataset.error = String(!!listFeedback?.error);
  const taskFeedback = feedback?.forTask && !listFeedback ? feedback : null;
  ui.taskFeedback.textContent = taskFeedback?.text || "";
  ui.taskFeedback.dataset.error = String(!!taskFeedback?.error);
  const message = (feedback?.forTask ? null : feedback) || (snapshot?.inputBlocked ? {text: snapshot.inputBlocked} : null);
  ui.actionFeedback.textContent = message ? message.text : "";
  ui.actionFeedback.dataset.error = String(!!(message && message.error));
  ui.newConversation.disabled = posting || !online || !creation;
  if (ui.newDialog.open) {
    const blocked = !online ? "Aguardando conexão com o Clodagy…"
      : creation?.scanning ? "Verificando os agentes no computador…"
      : !creation?.agents.length ? "Nenhum agente disponível para conversar."
      : "";
    ui.create.disabled = posting || !!blocked || !ui.newAgent.value;
    ui.cancelCreate.disabled = posting;
    ui.create.textContent = posting ? "Criando…" : "Criar conversa";
    ui.createFeedback.textContent = createError || blocked;
    ui.createFeedback.dataset.error = String(!!createError);
  }
}

async function refresh() {
  clearTimeout(refresh.next);
  if (!token || connectionRejected) return;
  if (polling) { refresh.again = true; return; }
  if (document.hidden && !alertsOn && !pairingPending) return;
  polling = true;
  const task = selected;
  const child = selectedChild;
  const team = activeTeam();
  const page = section;
  const session = token;
  const generation = sessionGeneration;
  const background = document.hidden;
  try {
    const response = await api(background ? {op:"snapshot"} : {
      op: "snapshot", task, child, team,
      teams: page === "teams" && !team && task === null,
      monitor: page === "dashboard" && !document.hidden
    });
    if (session !== token || generation !== sessionGeneration || connectionRejected) return;
    if (!navigator.onLine) {
      if (pairingPending) pairingFailed("Sem conexão. Confira a rede privada e tente novamente.");
      return;
    }
    if (pairingPending) {
      pairingPending = false;
      ui.pairFeedback.textContent = "";
      ui.pair.hidden = true;
      document.querySelector("main").hidden = false;
      ui.mainNav.hidden = ui.refresh.hidden = false;
      ui.retryConnection.hidden = true;
      ui.retryConnection.disabled = false;
      renderShell();
    }
    if (!linkVerified) {
      linkVerified = true;
      const saveLink = saveAfterPairing;
      saveAfterPairing = false;
      updateSavedLink(session, saveLink ? "save" : "touch");
    }
    setTeamControl(response.teamControl);
    if (background) { notifyChanges(response.tasks, response.decisions || []); return; }
    creation = response.creation;
    if (ui.newDialog.open && creation) updateCreationChoices();
    connected("live", "Ao vivo");
    tasks(response.tasks);
    renderOverview(response);
    if (task === selected && child === selectedChild) detailView(response.detail);
    if (page === section && team === activeTeam() && selected === null && page === "teams") {
      renderTeams(response);
    }
  } catch (error) {
    if (session !== token || generation !== sessionGeneration || connectionRejected) return;
    if (error.status === 401) forgetLink();
    else if (error.status === 403) privateAccessRefused();
    else if (pairingPending) pairingFailed("Não foi possível verificar o link. Confira a rede privada e tente novamente.");
    else connected("error", "Reconectando…");
  } finally {
    polling = false;
    const again = refresh.again;
    refresh.again = false;
    if (token && !connectionRejected && (!document.hidden || alertsOn)) {
      refresh.next = setTimeout(refresh, again ? 0 : pollDelay());
    }
  }
}

async function createConversation(event) {
  event.preventDefault();
  if (ui.create.disabled || !online || posting) return;
  posting = true;
  createError = "";
  updateActions();
  try {
    const result = await api({
      op: "create",
      project: ui.newProject.value === "" ? null : Number(ui.newProject.value),
      agent: ui.newAgent.value,
      name: ui.newName.value.trim()
    });
    ui.newDialog.close();
    selectTask(result.id);
  } catch (error) {
    if (error.staleSession) return;
    if (error.status === 401) forgetLink();
    else if (error.status === 403) privateAccessRefused();
    else createError = error.status ? error.message : "Confira a lista de tarefas antes de tentar criar novamente.";
  } finally {
    posting = false;
    updateActions();
    refresh();
  }
}

async function submit(request, fromList = false) {
  const canShowFeedback = () => fromList || selected === request.task;
  if (!online || posting || !canShowFeedback()) return;
  const forTask = request.op === "set_finished";
  posting = true;
  feedback = null;
  updateActions();
  try {
    await api(request);
    if (!canShowFeedback()) return;
    if (request.op === "send" && ui.message.value === request.text) {
      ui.message.value = "";
      drafts.delete(request.task);
    }
    const status = {
      send: "Mensagem encaminhada.",
      decide: "Decisão encaminhada.",
      trust_claude: "Pasta autorizada. Você já pode enviar a mensagem.",
      set_finished: request.finished ? "Tarefa movida para Finalizadas." : "Tarefa reaberta."
    };
    feedback = {text: status[request.op], forTask, fromList};
  } catch (error) {
    if (error.staleSession) return;
    if (error.status === 401) forgetLink();
    else if (error.status === 403) privateAccessRefused();
    else if (canShowFeedback()) {
      feedback = {
        text: error.status ? error.message : "Resposta indisponível. Confira a conversa antes de repetir.",
        error: true, forTask, fromList
      };
    }
  } finally {
    posting = false;
    updateActions();
    refresh();
  }
}

ui.back.addEventListener("click", () => selectTask(null));
ui.minimize.addEventListener("click", minimizeTask);
ui.finishTask.addEventListener("click", () => {
  if (typeof snapshot?.finishAction === "boolean") {
    submit({op: "set_finished", task: snapshot.id, finished: snapshot.finishAction});
  }
});
ui.chatTab.addEventListener("click", () => showTeam(false));
ui.teamTab.addEventListener("click", () => showTeam(true));
ui.message.addEventListener("input", () => { feedback = null; updateActions(); });
ui.newConversation.addEventListener("click", () => {
  if (!creation) return;
  createError = "";
  ui.newName.value = "";
  updateCreationChoices(true);
  ui.newDialog.showModal();
  updateActions();
});
ui.cancelCreate.addEventListener("click", () => ui.newDialog.close());
ui.newDialog.addEventListener("cancel", (event) => {
  if (posting) event.preventDefault();
});
ui.newForm.addEventListener("input", () => { createError = ""; updateActions(); });
ui.newForm.addEventListener("submit", createConversation);
ui.composer.addEventListener("submit", (event) => {
  event.preventDefault();
  if (!ui.send.disabled) submit({op: "send", task: selected, text: ui.message.value});
});
