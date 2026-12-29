"use strict";

const pages = {tasks: "Tarefas", teams: "Equipes", pending: "Pendências", dashboard: "Painel"};
const svgNS = "http://www.w3.org/2000/svg";
function svg(tag, attributes) {
  const node = document.createElementNS(svgNS, tag);
  for (const [k, v] of Object.entries(attributes)) node.setAttribute(k, v);
  return node;
}
function icon(name) {
  const mark = svg("svg", {class: "icon", "aria-hidden":"true"});
  mark.append(svg("use", {href:"#i-" + name}));
  return mark;
}
function placeholder(symbol, title, text) {
  const box = element("div", null, "placeholder");
  box.append(icon(symbol), element("strong", title), element("p", text, "muted"));
  return box;
}
function normalize(value) {
  return value.trim().normalize("NFD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
}
function pref(key) {
  try { return localStorage.getItem("clodagy-" + key) === "yes"; } catch { return false; }
}
function remember(key, value) {
  try { localStorage.setItem("clodagy-" + key, value ? "yes" : "no"); } catch {}
}

let section = "tasks";
let runningOnly = false;
let teamId = null;
let team = null;
let teamOptions = null;
let roomChoices = null;
let teamFeedback = "";
let teamArea = "chat";
let selectedStep = null;
let teamControl = null;
let decisionSummaries = [];
let teamReview = null;
let suspendedReviewDraft = null;
let pendingDecisionFocus = null;
const confirmedVersions = new Set();
const teamDrafts = new Map();

function activeTeam() {
  return section === "teams" && selected === null ? teamId : null;
}
function renderShell() {
  const detail = selected !== null;
  const work = detail || section === "tasks";
  document.body.dataset.section = section;
  document.body.classList.toggle("show-detail", detail);
  ui.tasks.hidden = ui.pane.hidden = !work;
  for (const p of ["teams", "pending", "dashboard"]) ui[p].hidden = work || p !== section;
  for (const link of ui.mainNav.children) {
    if (link.dataset.page === section) link.setAttribute("aria-current", "page");
    else link.removeAttribute("aria-current");
  }
  ui.back.textContent = "‹ " + pages[section];
  ui.teamIndex.hidden = !!teamId;
  ui.teamView.hidden = !teamId;
  document.title = "Clodagy · " + pages[section];
  renderMinimized();
}
function switchPage(page) {
  if (!Object.hasOwn(pages, page)) return;
  closeTeamReview(false);
  pendingDecisionFocus = null;
  section = page;
  teamId = team = null;
  clearTeamBoard();
  ui.teamMessage.value = "";
  teamFeedback = "";
  runningOnly = false;
  ui.runningFilter.hidden = true;
  selectTask(null);
  filterTasks();
}
for (const link of ui.mainNav.children) link.addEventListener("click", () => switchPage(link.dataset.page));
ui.refresh.addEventListener("click", refresh);
ui.filter.addEventListener("input", filterTasks);
ui.runningFilter = button("Em execução ×", () => {
  runningOnly = false;
  ui.runningFilter.hidden = true;
  filterTasks();
}, "filter-chip");
ui.runningFilter.hidden = true;
ui.filter.parentNode.after(ui.runningFilter);
ui.runningLink.addEventListener("click", () => {
  switchPage("tasks");
  ui.filter.value = "";
  runningOnly = true;
  ui.runningFilter.hidden = false;
  filterTasks();
});
ui.pendingLink.addEventListener("click", () => switchPage("pending"));

function lineButton(title, subtitle, onClick, state) {
  const row = button(null, onClick, "line-button");
  const copy = element("span");
  copy.append(element("strong", title), element("small", subtitle));
  row.dataset.state = state;
  row.append(copy, element("span", null, "task-chevron"));
  return row;
}
function renderPending(pending, decisions) {
  const count = pending.length + decisions.length;
  ui.pendingCount.hidden = count === 0;
  ui.pendingCount.textContent = count > 99 ? "99+" : String(count);
  ui.attentionTotal.textContent = String(count);
  if (section !== "pending") return;
  replaceIfChanged(ui.pendingList, [pending, decisions, teamControl], () => {
    if (!count) return [placeholder("check", "Tudo em dia", "As aprovações, falhas e respostas para revisar aparecem aqui.")];
    const nodes = [];
    function block(label, items) {
      if (!items.length) return;
      const list = element("div", null, "surface");
      list.append(...items);
      nodes.push(element("h2", label + " · " + items.length), list);
    }
    function tasksFor(kind) {
      return pending.filter((t) => t.pending === kind).map((t) =>
        lineButton(t.name, t.project + " · " + t.status, () => selectTask(t.id), kind));
    }
    block("Sua decisão", tasksFor("decision"));
    block("Decisões de equipe", decisions.map((d) => {
      const room = d.team.startsWith("room:") ? taskIndex.get(Number(d.team.slice(5))) : null;
      const name = room?.name || d.name;
      const location = teamControl === true && d.actionable === true ? "no celular" : "no computador";
      return lineButton(d.role === d.kind ? name : name + " · " + d.role,
        d.kind + " " + location + " · " + (d.project || "Sem projeto"), () => openTeam(d.team, true, d.step), "decision");
    }));
    block("Falhas", tasksFor("failure"));
    block("Para revisar", tasksFor("review"));
    return nodes;
  });
}
function renderOverview(response) {
  const decisions = response.decisions || [];
  decisionSummaries = decisions;
  const waiting = new Set(decisions.map(d => d.team));
  const pending = response.tasks.filter(t => t.pending &&
    !(t.pending === "review" && t.room && waiting.has("room:" + t.id)));
  renderPending(pending, decisions);
  notifyChanges(response.tasks, decisions);
  if (section !== "dashboard") return;
  ui.runningTotal.textContent = String(response.tasks.filter((item) => item.running).length);
  const {activeAgents, activeChildren, system} = response;
  if (!system) return;
  replaceIfChanged(ui.computer, [activeAgents, activeChildren, system], () => {
    const metric = (name, text, value) => {
      const row = element("div", null, "metric");
      row.append(element("span", name), element("strong", text));
      if (Number.isFinite(value)) {
        const bar = element("progress");
        bar.setAttribute("aria-label", name);
        bar.max = 100;
        bar.value = value;
        bar.classList.toggle("high", value >= 90);
        row.append(bar);
      }
      return row;
    };
    const gib = (n) => (n / 1024).toLocaleString("pt-BR", {maximumFractionDigits: 1});
    const memory = (title, m) => m?.totalMiB
      ? metric(title, gib(m.usedMiB) + " de " + gib(m.totalMiB) + " GiB", 100 * m.usedMiB / m.totalMiB)
      : metric(title, m ? "Desativada" : "Indisponível");
    const cpu = Number.isFinite(system.cpu) ? system.cpu + "%" : "Aguardando amostra";
    return [metric("CPU", cpu, system.cpu), memory("Memória RAM", system.memory), memory("Swap", system.swap),
      metric("Agentes ativos", activeAgents), metric("Subagentes ativos", activeChildren)];
  });
}

function openTeam(id, flow = false, step = null) {
  if (!id) return;
  closeTeamReview(false);
  pendingDecisionFocus = section === "pending" ? {step} : null;
  section = "teams";
  teamId = id;
  selectedStep = step;
  team = null;
  teamFeedback = "";
  ui.teamDecisionStatus.textContent = "";
  ui.teamMessage.value = teamDrafts.get(id) || "";
  views.delete(ui.graph);
  views.delete(ui.steps);
  ui.teamHead.replaceChildren(element("p", "Carregando equipe…", "empty"));
  views.delete(ui.teamHead);
  clearTeamBoard();
  ui.teamThread.hidden = ui.flow.hidden = true;
  ui.teamControlJump.hidden = true;
  ui.teamChat.parentElement.hidden = true;
  ui.teams.scrollTop = 0;
  teamArea = flow ? "flow" : "chat";
  selectTask(null);
}
ui.teamsBack.addEventListener("click", () => switchPage("teams"));
function teamStatus(item) {
  const node = element("span", item.status, "status");
  node.dataset.state = item.attention ? "decision" : item.state;
  return node;
}
function progressRow(item) {
  const row = element("div", null, "team-progress");
  const meter = element("progress");
  meter.max = Math.max(item.progress.total, 1);
  meter.value = item.progress.completed;
  meter.setAttribute("aria-label", "Etapas concluídas");
  row.append(meter, element("small", item.progress.completed + " de " + item.progress.total + " etapas"));
  return row;
}
function teamHeading(item, titleTag) {
  const row = element("div", null, "team-heading");
  const copy = element("div");
  const project = element("small", null, "project");
  project.append(icon("folder"), item.project);
  copy.append(project, element(titleTag, item.name));
  row.append(copy, teamStatus(item));
  return row;
}
function renderTeams(response) {
  if (!teamId) {
    teamOptions = response.teamCreation;
    updateTeamActions();
    replaceIfChanged(ui.teamList, response.teams || [], (items) => {
      if (!items.length) return [placeholder("team", "Nenhuma sala ou execução", "Crie uma sala com uma equipe salva ou inicie uma execução no computador.")];
      return items.map((item) => {
        const card = button(null, () => openTeam(item.id, item.kind === "run"), "team-card");
        card.append(teamHeading(item, "strong"));
        if (item.goal) card.append(element("span", item.goal, "goal"));
        card.append(progressRow(item));
        return card;
      });
    });
    return;
  }
  const first = team === null;
  team = response.team;
  if (!team || team.id !== teamId) {
    team = null;
    expireTeamReview("Esta equipe não está mais disponível.");
    ui.teamHead.replaceChildren(element("p", "Esta equipe não está mais disponível.", "empty"));
    views.delete(ui.teamHead);
    clearTeamBoard();
    ui.teamThread.hidden = ui.flow.hidden = ui.teamChat.parentElement.hidden = true;
    ui.teamControlJump.hidden = true;
    updateTeamActions();
    return;
  }
  const {name, status, state, progress, project, attention, goal, messages} = team;
  const controls = availableTeamActions();
  const forComputer = attention && (!controls.length || decisionSummaries.some((decision) =>
    decision.team === team.id && decision.actionable !== true));
  replaceIfChanged(ui.teamHead, [team.id, name, project, status, state, progress, goal, forComputer, teamControl], () => {
    const head = [teamHeading(team, "h1"), progressRow(team)];
    if (goal) {
      const summary = element("details", null, "objective");
      summary.append(element("summary", "Objetivo da rodada"), element("p", goal));
      head.push(summary);
    }
    if (forComputer) {
      const instruction = state === "awaitingReview" ? "Revise o plano no computador para iniciar a rodada."
        : "Há uma decisão de equipe aguardando no computador.";
      const hint = teamControl === false ? " Para decidir pelo celular quando disponível, ative “Permitir decisões de equipe pelo celular” em Preferências → Acesso remoto." : "";
      head.push(element("p", instruction + hint, "callout"));
    }
    return head;
  });
  ui.teamChat.parentElement.hidden = team.kind !== "room";
  if (team.kind !== "room" || !team.board?.length) clearTeamBoard();
  else ui.teamBoard.hidden = false;
  showTeamArea(team.kind === "room" ? teamArea : "flow");
  if (teamReview && !currentReviewAction(teamReview)) {
    expireTeamReview("Esta decisão mudou. Revise o estado atual antes de continuar.");
  } else if (teamReview) {
    teamReview.awaitingRefresh = false;
  }
  updateTeamActions();
  if (pendingDecisionFocus) {
    const focus = [...ui.teamDecisions.querySelectorAll("[data-review-step]")]
      .find((control) => control.dataset.reviewStep === String(pendingDecisionFocus.step) && !control.disabled);
    if (focus) focus.focus();
    else focusTeamHeading();
    pendingDecisionFocus = null;
  }
  if (teamArea !== "chat") return;
  const pane = ui.teamMessages;
  const stick = first || pane.scrollHeight - pane.scrollTop - pane.clientHeight < 48;
  replaceIfChanged(pane, [teamId, messages], () => {
    if (!messages.length) return [placeholder("team", "Conversa da equipe", "Envie um pedido ao coordenador para começar.")];
    return messages.map((post) => {
      const row = bubble({author: post.name, user: post.speaker === "user", text: post.text, time: post.time});
      if (post.taskId && post.taskId !== team.taskId) {
        const open = button(post.name, () => selectTask(post.taskId), "inline-link");
        open.setAttribute("aria-label", "Abrir conversa de " + post.name);
        open.append(element("span", null, "task-chevron"));
        row.querySelector(".message-author").replaceWith(open);
      }
      return row;
    });
  });
  if (stick) pane.scrollTop = pane.scrollHeight;
}
function clearTeamBoard() {
  if (team) delete team.board;
  ui.teamBoardPane.hidden = ui.teamBoard.hidden = true;
  ui.teamBoard.setAttribute("aria-pressed", "false");
  ui.teamBoardList.replaceChildren();
  views.delete(ui.teamBoardList);
  if (teamArea === "board") showTeamArea("chat");
}

function showTeamArea(area) {
  teamArea = area;
  ui.teams.classList.toggle("reading-team", area === "chat" && !!teamId);
  ui.teamThread.hidden = area !== "chat";
  ui.flow.hidden = area !== "flow";
  ui.teamBoardPane.hidden = area !== "board";
  ui.teamChat.setAttribute("aria-pressed", String(area === "chat"));
  ui.teamFlow.setAttribute("aria-pressed", String(area === "flow"));
  ui.teamBoard.setAttribute("aria-pressed", String(area === "board"));
  if (team) {
    const actionCount = availableTeamActions().length;
    ui.teamControlJump.hidden = area === "flow" || (!actionCount && !team.batch);
    ui.teamControlJump.textContent = actionCount ? "Ver decisões no Fluxo" : "Ver lote no Fluxo";
    if (area === "flow") {
      renderTeamControls();
      renderFlow(team.steps);
    }
  }
  if (area === "board" && team?.board) renderTeamBoard(team.board);
}

function renderTeamBoard(cards) {
  const labels = {todo:"A fazer", doing:"Em andamento", blocked:"Bloqueado", review:"Para revisar", done:"Concluído"};
  replaceIfChanged(ui.teamBoardList, [teamId, cards], () => cards.map((card) => {
    const row = element("li", null, "board-card");
    row.dataset.card = card.id;
    const copy = element("div");
    copy.append(element("strong", card.title), element("small", card.owner || "Sem responsável"));
    if (card.running) copy.append(element("small", "Rodada em execução", "board-live"));
    const status = element("span", labels[card.state] || "—", "status");
    status.dataset.state = card.state;
    row.append(copy, status);
    return row;
  }));
}

ui.teamChat.addEventListener("click", () => {
  if (team) { teamArea = "chat"; renderTeams({team}); }
});
ui.teamFlow.addEventListener("click", () => showTeamArea("flow"));
ui.teamControlJump.addEventListener("click", () => {
  showTeamArea("flow");
  const heading = ui.flow.querySelector("section:not([hidden]) h2");
  if (heading) {
    heading.tabIndex = -1;
    heading.focus();
  }
});
ui.teamBoard.addEventListener("click", () => { if (team?.board?.length) showTeamArea("board"); });
ui.teamMessage.addEventListener("input", () => {
  if (teamId) teamDrafts.set(teamId, ui.teamMessage.value);
  teamFeedback = "";
  updateTeamActions();
});
function updateTeamActions() {
  ui.newRoom.disabled = !online || posting || !teamOptions;
  ui.teamSend.disabled = !online || posting || !team?.composer.enabled || !ui.teamMessage.value.trim();
  ui.teamFeedback.textContent = team?.composer.reason || teamFeedback || "";
  for (const control of ui.flow.querySelectorAll(".team-review-open")) {
    control.disabled = !online || !activeTeam() || teamControl !== true || posting;
  }
  updateTeamReview();
  if (ui.roomDialog.open) {
    ui.createRoom.disabled = !online || posting || !ui.coordinator.value || !ui.template.value;
    ui.closeRoom.disabled = posting;
  }
}
ui.teamComposer.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (ui.teamSend.disabled || !activeTeam()) return;
  const id = teamId;
  const text = ui.teamMessage.value;
  posting = true;
  teamFeedback = "Enviando…";
  updateActions();
  try {
    await api({op:"team_send", team:id, text});
    if (teamDrafts.get(id) === text) teamDrafts.delete(id);
    if (teamId === id) {
      if (ui.teamMessage.value === text) ui.teamMessage.value = "";
      teamFeedback = "Pedido enviado.";
      // A resized keyboard can leave the previous messages above the fold.
      // Follow the reply only in the conversation where the user just sent.
      if (activeTeam() === id && teamArea === "chat") {
        ui.teamMessages.scrollTop = ui.teamMessages.scrollHeight;
      }
    }
  } catch (err) {
    if (err.staleSession) return;
    if (err.status === 401) forgetLink();
    else if (err.status === 403) privateAccessRefused();
    else if (teamId === id) teamFeedback = err.status ? err.message : "Confira a sala antes de reenviar.";
  } finally {
    posting = false;
    updateActions();
    refresh();
  }
});
ui.newRoom.addEventListener("click", () => {
  roomChoices = teamOptions;
  ui.template.replaceChildren(...roomChoices.templates.map((item) => option(item.id, item.name)));
  ui.coordinator.replaceChildren(...teamOptions.coordinators.map((item) => option(item.id, item.name)));
  ui.roomProject.replaceChildren(option("", "Sem projeto"), ...roomChoices.projects.map((item) => option(item.id, item.name)));
  ui.roomName.value = "";
  ui.template.dispatchEvent(new Event("change"));
  ui.roomError.textContent = !roomChoices.templates.length ? "Salve uma equipe no computador para criar a sala."
    : !ui.coordinator.value ? "Nenhum perfil de coordenação disponível." : "";
  ui.roomDialog.showModal();
  updateTeamActions();
});
ui.template.addEventListener("change", () => {
  const choice = roomChoices.templates.find((item) => String(item.id) === ui.template.value);
  ui.roles.textContent = choice?.roles.join(" · ") || "";
});
ui.closeRoom.addEventListener("click", () => ui.roomDialog.close());
ui.roomDialog.addEventListener("cancel", (e) => { if (posting) e.preventDefault(); });
ui.roomForm.addEventListener("submit", async (e) => {
  e.preventDefault();
  if (ui.createRoom.disabled) return;
  const item = roomChoices.templates.find((t) => String(t.id) === ui.template.value);
  if (!item) return;
  posting = true;
  ui.roomError.textContent = "";
  updateActions();
  try {
    const result = await api({op: "team_create", template: item.id, version: item.version,
      project: ui.roomProject.value === "" ? null : Number(ui.roomProject.value),
      projectVersion: roomChoices.projects.find((p) => String(p.id) === ui.roomProject.value)?.version,
      agent: ui.coordinator.value, name: ui.roomName.value.trim()});
    ui.roomDialog.close();
    openTeam(result.id);
  } catch (err) {
    if (err.staleSession) return;
    if (err.status === 401) forgetLink();
    else if (err.status === 403) privateAccessRefused();
    else ui.roomError.textContent = err.status ? err.message : "Confira a lista de salas antes de repetir.";
  } finally {
    posting = false;
    updateActions();
    refresh();
  }
});

const reviewLabels = {
  plan: ["Revisar plano", [["start", "Iniciar plano"], ["discard", "Descartar plano"]]],
  release: ["Revisar liberação", [["release", "Liberar etapa"], ["deny", "Recusar etapa"]]],
  verdict: ["Revisar parecer", [["approve", "Aprovar parecer"], ["reject", "Reprovar parecer"]]],
};
const numberBr = new Intl.NumberFormat("pt-BR");
const evidenceLimit = 4000;
// This revision describes the preview the browser can render, separate from the decision version.
const advancedReviewVersion = 1;
const checkpointLabel = "Checkpoint automático dos arquivos rastreados antes do envio";

function setTeamControl(value) {
  const next = typeof value === "boolean" ? value : null;
  if (teamControl === next) return;
  teamControl = next;
  if (teamControl !== true) {
    expireTeamReview("As decisões pelo celular foram desativadas no computador.");
    if (activeTeam() && team) showTeamArea(teamArea);
  }
}

function hasReviewText(value) {
  return typeof value === "string" && !!value.trim();
}

function supportsAdvancedReview(action) {
  const {kind, advanced, skill, share, summarize, summaryExecutor, card, sequential, checkpointOverrides} = action;
  const steps = kind === "plan" && Array.isArray(action.steps) ? action.steps : [action];
  if (!steps.every((step) => step && (step.model == null || hasReviewText(step.model)) &&
      (step.effort == null || hasReviewText(step.effort)) &&
      (step.autoCheckpoint == null || typeof step.autoCheckpoint === "boolean"))) return false;
  const flags = [share, summarize, sequential, checkpointOverrides];
  if (advanced == null || advanced === false) {
    return skill == null && flags.every((flag) => flag == null || flag === false) && summaryExecutor == null && card == null;
  }
  if (advanced !== true || (kind !== "plan" && kind !== "release")) return false;
  const stepOptions = steps.some((step) => step.model || step.effort || step.autoCheckpoint === true);
  return (skill != null || card != null || flags.includes(true) || stepOptions) &&
    flags.every((flag) => flag == null || typeof flag === "boolean") &&
    (summarize === true ? hasReviewText(summaryExecutor) : summaryExecutor == null) &&
    (card == null || hasReviewText(card.title)) &&
    (skill == null || (hasReviewText(skill.name) && Array.isArray(skill.routes) && skill.routes.every((route) =>
      hasReviewText(route?.title) && Array.isArray(route.stages) && route.stages.every(hasReviewText))));
}

function availableTeamActions() {
  if (teamControl !== true || !Array.isArray(team?.actions)) return [];
  return team.actions.filter((action) => {
    if (typeof action?.version !== "string" || !action.version || !Number.isSafeInteger(action.blocked) ||
        action.blocked < 0 || confirmedVersions.has(action.version) || !supportsAdvancedReview(action)) return false;
    if (action.kind === "plan") {
      return action.step === null && Array.isArray(action.steps) && action.steps.length > 0 && action.steps.every((step) =>
        typeof step?.role === "string" && typeof step.executor === "string" &&
        typeof step.instruction === "string" && Array.isArray(step.dependsOn) &&
        typeof step.requiresApproval === "boolean" && typeof step.requiresVerdict === "boolean" && typeof step.independent === "boolean");
    }
    if (!Number.isSafeInteger(action.step) || !team.steps.some((step) => step.id === action.step)) return false;
    if (action.kind === "release") return typeof action.instruction === "string" && typeof action.independent === "boolean";
    if (action.kind === "verdict") return typeof action.answer === "string" && !!action.answer.trim();
    return false;
  });
}

function batchStop() {
  const batch = team?.batch;
  if (teamControl !== true || typeof batch?.version !== "string" || !batch.version || batch.stopping || batch.result != null || confirmedVersions.has(batch.version)) return null;
  return {kind:"batch", version:batch.version, waiting:batch.waiting, current:batch.current};
}

function stopLabel(batch) {
  return batch.waiting ? "Cancelar lote" : "Parar após este cartão";
}

function reviewSpec(action) {
  return action.kind === "batch" ? [stopLabel(action), [["stop", action.waiting ? "Confirmar cancelamento" : "Confirmar parada"]]]
    : reviewLabels[action.kind];
}

function reviewButton(label, action, primary = true) {
  const control = button(label, () => openTeamReview(action, control), "team-review-open" + (primary ? " primary" : ""));
  control.dataset.kind = action.kind;
  if (action.kind !== "batch") control.dataset.reviewStep = String(action.step);
  control.disabled = !online || posting;
  return control;
}

function reviewDetails(rows) {
  const list = element("dl", null, "review-details");
  for (const [label, value] of rows) {
    const line = element("div");
    line.append(element("dt", label), element("dd", value));
    list.append(line);
  }
  return list;
}

function renderTeamControls() {
  const actions = availableTeamActions();
  const steps = team.steps;
  const focused = document.activeElement;
  ui.teamDecisions.hidden = !actions.length;
  replaceIfChanged(ui.teamDecisions, [team.id, actions, steps.map((step) => step.role)], () => {
    if (!actions.length) return [];
    const list = element("div", null, "surface team-decision-list");
    for (const action of actions) {
      const title = {plan:"Plano aguardando revisão", release:"Liberação pendente", verdict:"Parecer pendente"}[action.kind];
      const step = steps.find((item) => item.id === action.step);
      const card = element("article", null, "team-decision-card");
      const copy = element("div");
      copy.append(element("h3", title), element("p", step ? `${step.id + 1} · ${step.role}`
        : `${action.steps.length} ${action.steps.length === 1 ? "etapa" : "etapas"}`, "meta"));
      const review = reviewButton(reviewSpec(action)[0], action);
      if (step) review.setAttribute("aria-label", `${review.textContent} · ${step.role}`);
      card.append(copy, review);
      list.append(card);
    }
    return [element("h2", `Decisões da equipe (${actions.length})`), list];
  });
  const batch = team.batch;
  ui.teamBatch.hidden = !batch;
  // Keep the stop control independent from progress updates and token counts.
  const stop = batchStop();
  ui.teamBatchAction.hidden = !stop;
  replaceIfChanged(ui.teamBatchAction, [team.id, stop], () => stop ? [reviewButton(stopLabel(stop), stop, false)] : []);
  replaceIfChanged(ui.teamBatchDetail, [team.id, batch], () => batch ? batchDetails(batch) : []);
  if (focused?.classList.contains("team-review-open") && !focused.isConnected) {
    const current = [...ui.flow.querySelectorAll(".team-review-open")].find((control) =>
      control.dataset.kind === focused.dataset.kind && control.dataset.reviewStep === focused.dataset.reviewStep);
    if (current && !current.disabled) current.focus({preventScroll:true});
    else focusTeamHeading();
  }
}

function batchDetails(batch) {
  const {completed, total, tokens, partial, limit, current, next, waiting, stopping, result} = batch;
  const phase = result != null ? "Encerrado" : stopping ? "Encerrando" : waiting ? "Aguardando início" : "Em andamento";
  const bar = element("progress");
  bar.value = completed;
  bar.max = Math.max(total, 1);
  bar.setAttribute("aria-label", "Cartões concluídos no lote");
  const cardCount = `${numberBr.format(completed)} de ${numberBr.format(total)} concluídos`;
  const caption = element("div", null, "batch-caption");
  caption.append(element("strong", phase), element("span", cardCount, "meta"));
  const measurement = `${numberBr.format(tokens)}${partial ? " · medição incompleta" : ""}`;
  const rows = [["Tokens medidos", measurement], ["Limite de tokens", limit ? numberBr.format(limit) : "Sem limite"]];
  if (current) rows.push([waiting ? "Cartão aguardando início" : "Cartão atual", current]);
  const details = [caption, bar, reviewDetails(rows)];
  if (stopping) details.push(element("p", "O lote será encerrado após o cartão atual.", "callout"));
  if (next?.length) {
    const queue = element("ol", null, "batch-queue");
    queue.append(...next.map((title) => element("li", title)));
    details.push(element("h3", "Próximos cartões"), queue);
  }
  if (result != null) details.push(element("p", result, "batch-result"));
  return details;
}

function currentReviewAction(review) {
  if (!review || activeTeam() !== review.team || team?.id !== review.team) return null;
  const {kind, version, step, waiting, current} = review.action;
  if (kind === "batch") {
    const latest = batchStop();
    return latest?.version === version && latest.waiting === waiting && latest.current === current ? latest : null;
  }
  return availableTeamActions().find((action) => action.kind === kind && action.version === version && action.step === step &&
    (!(action.advanced || review.action.advanced) || JSON.stringify(action) === JSON.stringify(review.action)));
}

function reviewModelDetails({model, effort}) {
  const rows = [];
  if (model) rows.push(["Modelo", model]);
  if (effort) rows.push(["Esforço", effort]);
  return rows;
}

function reviewStepDetails(step, steps, checkpointOverrides) {
  const row = element("li");
  const dependencyNames = step.dependsOn.map((id) => steps.find((item) => item.id === id)?.role ?? `Etapa ${id + 1}`);
  const requirements = [step.requiresApproval ? "Liberação manual" : "Liberação automática",
    step.requiresVerdict ? "Parecer obrigatório" : "Parecer não exigido"];
  if (step.independent) requirements.push("Execução independente");
  if (step.autoCheckpoint) requirements.push(checkpointLabel);
  else if (checkpointOverrides) requirements.push("Checkpoint automático desativado");
  row.append(element("h3", step.role), reviewDetails([
    ["Executor", step.executor], ...reviewModelDetails(step), ["Instrução", step.instruction || "Instrução em branco"],
    ["Dependências", dependencyNames.join(", ") || "Nenhuma"], ["Execução", requirements.join(" · ")],
  ]));
  return row;
}

function reviewSkillRoutes(routes) {
  const list = element("ul", null, "review-skill-routes");
  list.setAttribute("role", "list");
  for (const route of routes) {
    const item = element("li");
    item.append(element("strong", route.title));
    if (route.stages.length) {
      const stages = element("ol", null, "review-skill-stages");
      stages.append(...route.stages.map((stage) => element("li", stage)));
      item.append(stages);
    }
    list.append(item);
  }
  return list;
}

function reviewAdvancedDetails(action) {
  const {kind, skill, share, summarize, summaryExecutor, card, sequential} = action;
  const plan = kind === "plan";
  const content = [];
  if (skill) {
    const notice = element("div", null, "review-skill");
    notice.append(reviewDetails([["Skill local", skill.name]]),
      element("p", "A skill roda no computador com as permissões da CLI. O orquestrador segue o SKILL.md conforme o pedido."));
    if (skill.routes.length) {
      notice.append(element("h4", "Rotas da skill"), reviewSkillRoutes(skill.routes));
    }
    content.push(notice);
  }
  const rows = [];
  if (card) rows.push(["Cartão do quadro", card.title]);
  if (sequential) rows.push(["Execução em sequência", "Uma etapa por vez, respeitando as dependências e os pareceres obrigatórios."]);
  if (share) rows.push(["Compartilhamento de respostas", "Trechos das respostas podem seguir para as etapas que dependem diretamente delas. Etapas independentes ficam de fora do compartilhamento."]);
  if (summarize) rows.push(["Síntese do orquestrador", "Após a conclusão de todas as etapas, um turno adicional poderá enviar trechos das respostas ao orquestrador."],
    ["Executor da síntese", summaryExecutor]);
  if (rows.length) content.push(reviewDetails(rows));
  if (!content.length) return null;
  const section = element("section", null, "review-resources");
  section.append(element("h3", plan ? "Recursos do plano" : "Recursos da etapa"), ...content);
  return section;
}

function reviewContent(action) {
  const content = [reviewDetails([["Equipe", team.name], ["Projeto", team.project || "Sem projeto"],
    ["Objetivo", action.goal || team.goal || "Objetivo não registrado"]])];
  const step = team.steps.find((item) => item.id === action.step);
  const blocked = action.blocked > 0 ? ` e bloqueia ${action.blocked} ${action.blocked === 1 ? "etapa dependente" : "etapas dependentes"}` : "";
  const criteria = [["Restrições", action.constraints], ["Critérios de aceitação", action.criteria]]
    .filter(([, value]) => typeof value === "string" && value.trim());
  const advanced = action.advanced ? reviewAdvancedDetails(action) : null;
  let effect;
  if (action.kind === "plan") {
    content.push(reviewDetails([["Restrições", action.constraints || "Nenhuma"], ["Critérios de aceitação", action.criteria || "Nenhum"]]));
    if (advanced) content.push(advanced);
    const list = element("ol", null, "review-plan");
    list.append(...action.steps.map((item) => reviewStepDetails(item, action.steps, action.checkpointOverrides)));
    content.push(element("h3", "Etapas do plano"), list);
    effect = action.skill ? "Iniciar autoriza a execução da skill no computador, conforme as liberações do plano."
      : "Iniciar libera a execução das etapas prontas.";
    if (action.card) effect += " O início da rodada coloca o cartão em andamento no quadro.";
    effect += " Descartar encerra a revisão sem executar o plano.";
  } else if (action.kind === "release") {
    const details = [["Etapa", step.role], ["Executor", step.executor || "Perfil da equipe"],
      ...reviewModelDetails(action), ["Instrução", action.instruction || "Instrução em branco"],
      ["Execução independente", action.independent ? "Sim" : "Não"]];
    if (action.autoCheckpoint) details.push(["Antes da execução", checkpointLabel]);
    else if (action.checkpointOverrides) details.push(["Antes da execução", "Checkpoint automático desativado"]);
    content.push(reviewDetails([...details, ...criteria]));
    if (advanced) content.push(advanced);
    effect = `Liberar encaminha a instrução ao executor. Recusar cancela esta etapa${blocked}.`;
  } else if (action.kind === "verdict") {
    content.push(reviewDetails([["Etapa", step.role], ["Resposta da etapa", action.answer], ...criteria]));
    if (step.taskId != null) content.push(button("Abrir conversa da etapa", () => selectTask(step.taskId), "inline-link"));
    effect = `Aprovar permite avançar após as verificações do computador. Reprovar rejeita a entrega${blocked}. A evidência fica registrada com a decisão.`;
  } else {
    const {completed, total, next} = team.batch;
    content.push(reviewDetails([[action.waiting ? "Cartão aguardando início" : "Cartão atual", action.current || "—"],
      ["Cartões concluídos", `${completed} de ${total}`], ["Próximos cartões", next?.join("\n") || "Nenhum"]]));
    effect = action.waiting ? "Cancela o lote enquanto o próximo cartão aguarda início." : "O cartão atual pode terminar. Os próximos cartões não serão iniciados.";
  }
  const consequence = element("section", null, "review-effect");
  consequence.append(element("h3", "Efeito da decisão"), element("p", effect));
  return [...content, consequence];
}

function openTeamReview(action, source) {
  const review = {team:activeTeam(), action, source};
  if (!online || posting || ui.teamDecisionDialog.open || !currentReviewAction(review)) return;
  teamReview = review;
  const resumeEvidence = suspendedReviewDraft?.team === review.team &&
      suspendedReviewDraft.version === action.version ? suspendedReviewDraft.evidence : "";
  suspendedReviewDraft = null;
  ui.teamDecisionStatus.textContent = "";
  ui.teamDecisionError.textContent = "";
  ui.teamReviewBody.hidden = false;
  ui.teamEvidence.value = resumeEvidence;
  ui.teamEvidenceField.hidden = ui.teamEvidence.disabled = action.kind !== "verdict";
  ui.closeTeamDecision.textContent = "Voltar";
  const [title, choices] = reviewSpec(action);
  ui.teamDecisionTitle.textContent = title;
  ui.teamDecisionContent.replaceChildren(...reviewContent(action));
  ui.teamDecisionChoices.replaceChildren(...choices.map(([choice, label], index) => {
    const control = element("button", label, index === 0 && action.kind !== "batch" ? "primary" : "review-negative");
    control.type = "submit";
    control.value = choice;
    return control;
  }));
  ui.teamDecisionDialog.showModal();
  ui.teamReviewBody.scrollTop = 0;
  ui.teamDecisionTitle.focus({preventScroll:true});
  updateTeamReview();
}

function expireTeamReview(message) {
  if (!teamReview || teamReview.expired) return;
  teamReview.expired = true;
  ui.teamReviewBody.hidden = true;
  ui.teamDecisionContent.replaceChildren();
  ui.teamDecisionChoices.replaceChildren();
  ui.teamEvidenceField.hidden = ui.teamEvidence.disabled = true;
  ui.teamEvidence.value = "";
  ui.teamDecisionError.textContent = message;
  ui.closeTeamDecision.textContent = "Fechar";
  ui.closeTeamDecision.disabled = false;
  ui.closeTeamDecision.focus();
}

function focusTeamHeading() {
  const heading = ui.teamHead.querySelector("h1");
  if (heading) {
    heading.tabIndex = -1;
    heading.focus({preventScroll:true});
  }
}

function closeTeamReview(restore = true) {
  const review = teamReview;
  if (!review) return;
  teamReview = null;
  ui.teamDecisionDialog.close();
  ui.teamDecisionContent.replaceChildren();
  ui.teamDecisionChoices.replaceChildren();
  ui.teamDecisionError.textContent = "";
  ui.teamEvidence.value = "";
  if (!restore) return;
  if (!review.expired && !confirmedVersions.has(review.action.version) && !review.source.disabled && review.source.isConnected) {
    review.source.focus({preventScroll:true});
  } else if (activeTeam() === review.team) {
    focusTeamHeading();
  }
}

function updateTeamReview() {
  if (!teamReview || teamReview.expired) return;
  const needsEvidence = teamReview.action.kind === "verdict";
  const count = needsEvidence ? Array.from(ui.teamEvidence.value.trim()).length : 0;
  if (needsEvidence) ui.teamEvidenceCount.textContent = `${numberBr.format(count)} de 4.000 caracteres`;
  ui.teamEvidence.readOnly = posting;
  ui.closeTeamDecision.disabled = !!teamReview.sending;
  for (const choice of ui.teamDecisionChoices.children) {
    choice.disabled = !online || posting || !!teamReview.awaitingRefresh || (needsEvidence && (count === 0 || count > evidenceLimit));
  }
}

ui.teamEvidence.addEventListener("input", updateTeamReview);
ui.closeTeamDecision.addEventListener("click", () => closeTeamReview());
ui.teamDecisionDialog.addEventListener("cancel", (event) => {
  event.preventDefault();
  if (!teamReview?.sending || teamReview.expired) closeTeamReview();
});
ui.teamDecisionForm.addEventListener("submit", async (event) => {
  event.preventDefault();
  const review = teamReview;
  const control = event.submitter;
  if (!review || review.expired || !online || posting || !control || control.disabled || !currentReviewAction(review)) return;
  const request = {op:"team_decide", team:review.team, version:review.action.version, choice:control.value};
  if (review.action.advanced === true) request.reviewVersion = advancedReviewVersion;
  if (review.action.kind === "verdict") {
    const evidence = ui.teamEvidence.value.trim();
    if (!evidence || Array.from(evidence).length > evidenceLimit) return;
    request.evidence = evidence;
  }
  const session = token;
  posting = review.sending = true;
  ui.teamDecisionError.textContent = "";
  updateActions();
  try {
    const response = await api(request, () => session === token && navigator.onLine && online &&
      teamReview === review && !review.expired && !!currentReviewAction(review));
    if (response.ok !== true) throw new Error("Resposta inesperada");
    if (session !== token) return;
    confirmedVersions.add(request.version);
    if (activeTeam() === review.team) ui.teamDecisionStatus.textContent = "Decisão registrada.";
    if (teamReview === review) closeTeamReview();
    if (activeTeam() === review.team && team && teamArea === "flow") renderTeamControls();
  } catch (error) {
    if (error.staleSession || session !== token || teamReview !== review || review.expired) return;
    if (error.status === 401) forgetLink();
    else if (error.status === 403) privateAccessRefused();
    else if (error.status >= 500) expireTeamReview(error.message);
    else if (error.status) {
      review.awaitingRefresh = true;
      ui.teamDecisionError.textContent = error.message;
    }
    else expireTeamReview("Resposta indisponível. Confira o estado da equipe antes de decidir novamente.");
  } finally {
    posting = review.sending = false;
    updateActions();
    refresh();
  }
});

// A top-to-bottom graph keeps the common two-branch workflow readable in portrait.
let graphSize;
let scale = 1;
let fitted = true;
function graphLayout(steps) {
  const ranks = new Map();
  const todo = new Set(steps);
  while (todo.size) {
    const ready = [...todo].filter((s) => s.dependsOn.every((id) => ranks.has(id)));
    if (!ready.length) return null;
    for (const step of ready) {
      const rank = Math.max(-1, ...step.dependsOn.map((id) => ranks.get(id))) + 1;
      ranks.set(step.id, rank);
      todo.delete(step);
    }
  }
  const rows = [];
  for (const step of steps) (rows[ranks.get(step.id)] ??= []).push(step);
  const w = 154, h = 60, gap = 18, stride = 104;
  const width = Math.max(...rows.map((row) => row.length)) * (w + gap) - gap + 24;
  const height = (rows.length - 1) * stride + h + 28;
  const points = new Map();
  rows.forEach((row, r) => row.forEach((step, i) => {
    points.set(step.id, {x:width/2 + (i - (row.length-1)/2)*(w+gap), y:r*stride+14});
  }));
  return {width, height, points, w, h};
}
function graphScale(value, cx = ui.graph.clientWidth / 2, cy = ui.graph.clientHeight / 2) {
  if (!graphSize) return;
  const viewport = ui.graph;
  const drawing = viewport.firstElementChild;
  const oldX = (viewport.scrollLeft + cx - Math.max(0, (viewport.clientWidth - graphSize.width*scale)/2))/scale;
  const oldY = (viewport.scrollTop + cy)/scale;
  const minimum = Math.min(.6, (viewport.clientWidth - 2) / graphSize.width);
  scale = Math.min(2.6, Math.max(minimum, value));
  drawing.setAttribute("width", graphSize.width*scale);
  drawing.setAttribute("height", graphSize.height*scale);
  viewport.scrollLeft = oldX * scale - cx;
  viewport.scrollTop = oldY * scale - cy;
  byId("zoomOut").disabled = scale <= minimum;
  byId("zoomIn").disabled = scale >= 2.6;
}
function fitGraph() {
  if (!graphSize || ui.flow.hidden || !ui.graph.clientWidth) return;
  fitted = true;
  graphScale(Math.min(1.08, (ui.graph.clientWidth - 2) / graphSize.width));
  ui.graph.scrollLeft = (ui.graph.scrollWidth - ui.graph.clientWidth)/2;
  ui.graph.scrollTop = 0;
}
byId("zoomFit").addEventListener("click", fitGraph);
byId("zoomOut").addEventListener("click", () => { fitted = false; graphScale(scale / 1.25); });
byId("zoomIn").addEventListener("click", () => { fitted = false; graphScale(scale * 1.25); });
new ResizeObserver(() => { if (fitted) fitGraph(); }).observe(ui.graph);
let pinch = null;
function spread(touches) {
  return Math.hypot(touches[1].clientX - touches[0].clientX, touches[1].clientY - touches[0].clientY);
}
ui.graph.addEventListener("touchstart", (event) => {
  if (event.touches.length === 2) pinch = {scale, distance: Math.max(1, spread(event.touches))};
}, {passive:true});
ui.graph.addEventListener("touchmove", (event) => {
  if (event.touches.length !== 2 || !pinch || !event.cancelable) return;
  event.preventDefault();
  fitted = false;
  const [a, b] = event.touches;
  const box = ui.graph.getBoundingClientRect();
  graphScale(pinch.scale * spread(event.touches) / pinch.distance,
    (a.clientX+b.clientX)/2-box.left, (a.clientY+b.clientY)/2-box.top);
}, {passive:false});
for (const event of ["touchend","touchcancel"]) ui.graph.addEventListener(event, () => { pinch = null; });
function stepInfo(steps) {
  const step = steps.find((s) => s.id === selectedStep);
  if (!step) return;
  const names = step.dependsOn.map((id) => steps.find((item) => item.id === id)?.role).filter(Boolean);
  const info = element("article", null, "step-info");
  info.append(element("strong", step.role), teamStatus(step),
    element("p", step.executor || "Perfil da equipe", "meta"),
    element("p", names.length ? "Depende de " + names.join(", ") : "Início imediato", "meta"));
  if (step.activity && step.activity !== step.status) info.append(element("p", step.activity));
  if (step.taskId != null) info.append(button("Abrir conversa", () => selectTask(step.taskId), "primary"));
  return info;
}
function selectStep(id, scroll) {
  selectedStep = id;
  for (const g of ui.graph.querySelectorAll("[data-step]")) {
    g.classList.toggle("selected", Number(g.dataset.step) === id);
  }
  for (const b of ui.steps.querySelectorAll("[data-step]")) {
    b.setAttribute("aria-pressed", String(Number(b.dataset.step) === id));
  }
  const info = ui.steps.querySelector(".step-info");
  const next = stepInfo(team.steps);
  if (info && next) info.replaceWith(next);
  if (scroll) next?.scrollIntoView({block:"nearest"});
}
function graphDrawing(steps) {
  graphSize = graphLayout(steps);
  if (!graphSize) return element("p", "Confira as dependências na lista de etapas.", "empty");
  const {width,height,w,h,points} = graphSize;
  const image = svg("svg", {viewBox:"0 0 " + width + " " + height, "aria-hidden":"true"});
  for (const s of steps) {
    const end = points.get(s.id);
    for (const parent of s.dependsOn) {
      const from = points.get(parent);
      const y = from.y + h;
      const path = end.y-y > 56
        ? "M"+from.x+" "+y+" v12 H6 V"+(end.y-12)+" H"+end.x+" V"+end.y
        : "M"+from.x+" "+y+" C"+from.x+" "+(y+26)+" "+end.x+" "+(end.y-26)+" "+end.x+" "+end.y;
      image.append(svg("path",{d:path+" m-4 -6 4 5 4 -5",class:"edge"}));
    }
  }
  for (const s of steps) {
    const {x,y} = points.get(s.id);
    const g = svg("g", {"data-state":s.attention ? "decision" : s.state,"data-step":s.id,
      transform:"translate("+(x-w/2)+" "+y+")",class:s.id === selectedStep ? "selected" : ""});
    g.append(svg("rect", {width:w,height:h,rx:10}));
    const label = svg("text",{x:12,y:24});
    const role = (s.id + 1) + " · " + s.role;
    label.textContent = role.length > 18 ? role.slice(0,17) + "…" : role;
    const status = svg("text",{x:22,y:44,class:"node-status"});
    const short = {awaitingApproval:"A liberar", awaitingVerdict:"Aguardando parecer", waiting:"Aguardando"};
    status.textContent = short[s.state] || s.status;
    g.append(label, svg("circle",{cx:15,cy:40,r:3}), status);
    g.addEventListener("click", () => selectStep(s.id, true));
    image.append(g);
  }
  return image;
}
function renderFlow(steps) {
  ui.graph.hidden = !steps.length;
  ui.graph.previousElementSibling.hidden = !steps.length;
  if (!steps.length) {
    graphSize = null;
    ui.steps.replaceChildren(element("p", "Aguardando o plano da equipe.", "muted"));
    views.delete(ui.steps);
    views.delete(ui.graph);
    return;
  }
  if (!steps.some((s) => s.id === selectedStep)) {
    selectedStep = (steps.find((s) => s.attention) || steps.find((s) => s.state === "running") || steps[0]).id;
  }
  const changed = ui.graph.dataset.team !== team.id;
  ui.graph.dataset.team = team.id;
  replaceIfChanged(ui.graph, [team.id, steps.map(({id,role,state,status,dependsOn,attention}) =>
    [id,role,state,status,dependsOn,attention])], () => [graphDrawing(steps)]);
  if (graphSize && !ui.graph.querySelector("svg[width]")) {
    for (const text of ui.graph.querySelectorAll("text")) {
      if (text.getComputedTextLength() > 124) {
        text.setAttribute("textLength", 124);
        text.setAttribute("lengthAdjust", "spacingAndGlyphs");
      }
    }
    if (changed || fitted) fitGraph();
    else graphScale(scale);
  }
  replaceIfChanged(ui.steps, [team.id, steps], () => {
    const rows = element("div", null, "surface");
    for (const step of steps) {
      const row = lineButton((step.id+1) + " · " + step.role, step.status, () => selectStep(step.id, true),
        step.attention ? "decision" : step.state);
      row.setAttribute("aria-pressed", String(step.id === selectedStep));
      row.dataset.step = step.id;
      rows.append(row);
    }
    return [stepInfo(steps), rows];
  });
}

// Device preferences are separate from explicitly remembered links.
let eco = pref("eco");
let alertsOn = pref("alerts") && "Notification" in window && Notification.permission === "granted";
let notificationPermission = "Notification" in window ? Notification.permission : "unsupported";
let permissionStatus;
let previousEvents = null;
let previousDecisions = new Set();
let installPrompt;
const notificationTargets = new Map();
const notificationTestTarget = "test";
const notificationKey = "clodagy-notification-targets";
// Keep routing data only in this tab, like the minimized conversation IDs.
// A fresh private link starts a new session, including in a reused tab.
function saveNotificationTargets() {
  try {
    if (notificationTargets.size) sessionStorage.setItem(notificationKey, JSON.stringify([...notificationTargets]));
    else sessionStorage.removeItem(notificationKey);
  } catch {}
}
function clearNotificationTargets() {
  notificationTargets.clear();
  saveNotificationTargets();
}
function trackNotification(tag, target) {
  if (notificationTargets.size >= 24) notificationTargets.delete(notificationTargets.keys().next().value);
  notificationTargets.set(tag, target);
  saveNotificationTargets();
}
function consumeNotification(tag) {
  const target = notificationTargets.get(tag);
  if (notificationTargets.delete(tag)) saveNotificationTargets();
  return target;
}
if (token && !fragment && pref("alerts")) {
  try {
    const saved = JSON.parse(sessionStorage.getItem(notificationKey) || "[]");
    for (const [tag, target] of saved.slice(-24)) {
      if (typeof tag === "string" && /^clodagy-(?:test-)?[0-9-]{1,90}$/.test(tag) &&
          (target === null || target === notificationTestTarget || Number.isSafeInteger(target) && target > 0)) {
        notificationTargets.set(tag, target);
      }
    }
  } catch { clearNotificationTargets(); }
} else clearNotificationTargets();
const service = window.isSecureContext && "serviceWorker" in navigator
  ? navigator.serviceWorker.register("/sw.js", {scope:"/"}).then(() => navigator.serviceWorker.ready).catch(() => null)
  : Promise.resolve(null);
function isFirefoxAndroid() {
  return /Android/i.test(navigator.userAgent) && /Firefox/i.test(navigator.userAgent);
}
const installedWindow = appLaunch || matchMedia("(display-mode: standalone)").matches || !!navigator.standalone;
function showLocalNotification(body, tag) {
  return service.then(async (registration) => {
    if (!registration) throw new Error("worker-unavailable");
    if (typeof MessageChannel !== "function") throw new Error("message-channel-unavailable");
    const workers = [registration.active, registration.waiting]
      .filter((worker, index, list) => worker && worker.state !== "redundant" && list.indexOf(worker) === index);
    for (const worker of workers) {
      const acknowledged = await new Promise((resolve) => {
        const channel = new MessageChannel();
        let settled = false;
        const finish = (ok) => {
          if (settled) return;
          settled = true;
          clearTimeout(timer);
          channel.port1.close();
          resolve(ok);
        };
        // Android may display the notification before the worker replies.
        // A missing reply is not a refusal. Do not issue a second notice.
        const timer = setTimeout(() => finish(null), 1000);
        channel.port1.onmessage = (event) => finish(event.data?.ok === true);
        channel.port1.onmessageerror = () => finish(null);
        try { worker.postMessage({type:"show-notification", body, tag}, [channel.port2]); }
        catch { finish(false); }
      });
      if (acknowledged !== false) return;
    }
    // Do not create an ownerless notification from the page. Its click could
    // otherwise be routed to a different tab or a different session.
    throw new Error("notification-unavailable");
  });
}
function pollDelay() {
  if (document.hidden) return eco ? 60000 : 15000;
  if (!online) return eco ? 15000 : 4000;
  return eco ? 6000 : 1000;
}
function preferences() {
  const supported = "Notification" in window && "serviceWorker" in navigator;
  if (alertsOn && (!supported || !window.isSecureContext || notificationPermission !== "granted")) {
    alertsOn = false;
    remember("alerts", false);
    clearNotificationTargets();
  }
  ui.eco.setAttribute("aria-checked", String(eco));
  ui.ecoHint.textContent = eco ? "Atualiza a cada 6 segundos. Toque em atualizar para consultar agora."
    : "Reduzir a frequência de atualização para poupar bateria e dados.";
  ui.alerts.setAttribute("aria-checked", String(alertsOn));
  ui.testAlert.hidden = !alertsOn;
  ui.testAlert.disabled = !alertsOn;
  if (!alertsOn) ui.testAlertHint.hidden = true;
  if (!supported) {
    ui.alerts.disabled = true;
    ui.alertHint.textContent = "Notificações não estão disponíveis neste navegador.";
  } else if (!window.isSecureContext) {
    ui.alerts.disabled = true;
    ui.alertHint.textContent = "Notificações exigem uma conexão HTTPS segura.";
  } else if (!alertsOn && notificationPermission === "denied") {
    ui.alertHint.textContent = "Permissão bloqueada. Reative as notificações nas configurações do navegador.";
  } else if (alertsOn) {
    ui.alertHint.textContent = "Mantenha o painel aberto para receber avisos. Em segundo plano, podem atrasar. O app fechado não recebe avisos.";
  } else {
    ui.alerts.disabled = false;
    ui.alertHint.textContent = "Receba avisos de conclusões, falhas e aprovações com o painel aberto.";
  }
}
function applyNotificationPermission(state) {
  notificationPermission = state;
  const revoked = state !== "granted" && alertsOn;
  if (state !== "granted" && alertsOn) {
    alertsOn = false;
    remember("alerts", false);
    clearNotificationTargets();
  } else if (state === "granted" && pref("alerts")) {
    alertsOn = true;
  }
  preferences();
  if (revoked) ui.alertHint.textContent = "A permissão mudou nas configurações do dispositivo. Ative as notificações novamente para continuar.";
}
function syncNotificationPermission() {
  if (!("Notification" in window)) return applyNotificationPermission("unsupported");
  applyNotificationPermission(permissionStatus?.state ?? Notification.permission);
}
async function initializeNotificationPermission() {
  if (!("Notification" in window)) return applyNotificationPermission("unsupported");
  if (navigator.permissions && typeof navigator.permissions.query === "function") {
    try {
      const status = await navigator.permissions.query({name:"notifications"});
      permissionStatus = status;
      const changed = () => applyNotificationPermission(status.state);
      if (typeof status.addEventListener === "function") status.addEventListener("change", changed);
      else status.onchange = changed;
      applyNotificationPermission(status.state);
      return;
    } catch {}
  }
  applyNotificationPermission(Notification.permission);
}
ui.eco.addEventListener("click", () => {
  eco = !eco;
  remember("eco", eco);
  preferences();
  refresh();
});
ui.alerts.addEventListener("click", async () => {
  syncNotificationPermission();
  const enable = !alertsOn;
  let permissionRequest;
  if (enable) {
    try { permissionRequest = Notification.requestPermission(); }
    catch { permissionRequest = Promise.resolve("denied"); }
  }
  ui.alerts.disabled = true;
  try {
    if (enable) {
      notificationPermission = await permissionRequest;
      if (notificationPermission !== "granted") {
        preferences();
        ui.alertHint.textContent = "Permita as notificações nas configurações do navegador.";
        return;
      }
    }
    if (enable && !await service) {
      ui.alertHint.textContent = "As notificações não estão disponíveis nesta sessão.";
      return;
    }
    alertsOn = enable;
    remember("alerts", alertsOn);
    preferences();
    if (!alertsOn) {
      clearNotificationTargets();
      const worker = await service;
      if (typeof worker?.getNotifications === "function") {
        try {
          for (const note of await worker.getNotifications()) {
            if (note.tag?.startsWith("clodagy-")) note.close();
          }
        } catch {}
      }
    }
  } catch {
    ui.alertHint.textContent = "Este navegador não permitiu as notificações.";
  } finally { ui.alerts.disabled = false; }
});
ui.testAlert.addEventListener("click", async () => {
  ui.testAlert.disabled = true;
  ui.testAlertHint.hidden = false;
  ui.testAlertHint.textContent = "Enviando o aviso de teste…";
  try {
    const wasOn = alertsOn;
    syncNotificationPermission();
    if (!alertsOn) {
      if (wasOn) ui.alertHint.textContent = "A permissão mudou nas configurações do dispositivo. Ative as notificações novamente para continuar.";
      return;
    }
    if (!("Notification" in window) || notificationPermission !== "granted") {
      alertsOn = false;
      remember("alerts", false);
      preferences();
      ui.alertHint.textContent = "A permissão mudou nas configurações do dispositivo. Ative as notificações novamente para continuar.";
      return;
    }
    const worker = await service;
    if (!worker?.active || typeof MessageChannel !== "function") {
      ui.testAlertHint.textContent = "Este navegador não conseguiu enviar o aviso de teste. Confira a permissão e tente novamente.";
      return;
    }
    const tag = "clodagy-test-" + crypto.getRandomValues(new Uint32Array(3)).join("-");
    trackNotification(tag, notificationTestTarget);
    const androidApp = installedWindow && isFirefoxAndroid();
    try {
      await showLocalNotification(androidApp
        ? "Notificação de teste local. Se outra aba abrir, volte ao Clodagy pelos apps recentes."
        : "Notificação de teste local. Toque para voltar ao painel.", tag);
    } catch (error) {
      consumeNotification(tag);
      throw error;
    }
    if (!notificationTargets.has(tag)) return;
    let shown;
    try {
      if (typeof worker.getNotifications === "function") {
        shown = (await worker.getNotifications({tag})).some((note) => note.tag === tag);
      }
    } catch {}
    if (!notificationTargets.has(tag)) return;
    if (shown === true) {
      ui.testAlertHint.textContent = androidApp
        ? "Teste enviado. Se o Firefox abrir outra aba, volte ao Clodagy pelos apps recentes."
        : "Notificação de teste enviada neste dispositivo. O painel continua aberto.";
    } else {
      ui.testAlertHint.textContent = "Pedido de teste enviado. Este navegador não permite confirmar se o aviso apareceu.";
    }
  } catch {
    if ("Notification" in window && notificationPermission !== "granted") {
      alertsOn = false;
      remember("alerts", false);
      preferences();
      ui.alertHint.textContent = "A permissão mudou nas configurações do dispositivo. Ative as notificações novamente para continuar.";
    } else {
      ui.testAlertHint.textContent = "Não foi possível enviar o aviso de teste. Confira a permissão e tente novamente.";
    }
  } finally { ui.testAlert.disabled = !alertsOn; }
});
function notifyChanges(items, decisions) {
  const current = new Map(items.map((t) => [t.id, t]));
  const old = previousEvents;
  previousEvents = current;
  const prior = previousDecisions;
  const decisionKey = (d) => [d.team, d.kind, d.step].join(":");
  previousDecisions = new Set(decisions.map(decisionKey));
  if (!alertsOn || !old) return;
  const events = [];
  const waiting = new Set(decisions.map(d => d.team));
  for (const t of items) {
    const was = old.get(t.id);
    if (t.pending === "decision" && (was?.pending !== "decision" || was.approvalId !== t.approvalId)) {
      events.push(["Aprovação pendente", t.id]);
    }
    else if (t.pending === "failure" && (was?.pending !== "failure" || was.lastMessage !== t.lastMessage)) {
      events.push(["Falha em uma tarefa", t.id]);
    }
    else if (t.completed && !t.attention && !waiting.has("room:" + t.id) && (was ? was.running || was.lastMessage !== t.lastMessage : t.pending === "review")) {
      events.push(["Resposta concluída", t.id]);
    }
  }
  if (decisions.some((item) => !prior.has(decisionKey(item)))) events.push(["Decisão de equipe pendente", null]);
  if (!events.length) return;
  const [text, task] = events.length === 1 ? events[0] : [events.length + " atualizações no Clodagy", null];
  const tag = "clodagy-" + crypto.getRandomValues(new Uint32Array(4)).join("-");
  if (!token) return;
  trackNotification(tag, task);
  showLocalNotification(text, tag).catch(() => {
    // A pending send may fail after permission was revoked or the user
    // disconnected. Keep the newer state and its explanation in that case.
    if (!alertsOn || !notificationTargets.has(tag)) return;
    if (Notification.permission !== "granted") {
      applyNotificationPermission(Notification.permission);
      return;
    }
    // A failed delivery affects only this notice. Other clicks still have
    // valid destinations and permission to show future notices is unchanged.
    consumeNotification(tag);
    ui.alertHint.textContent = "Este aviso não foi enviado. As notificações continuam ativas. Você pode enviar um teste.";
  });
}
navigator.serviceWorker?.addEventListener("message", (event) => {
  if (event.data?.type === "notification-query") {
    const active = token && linkVerified && !connectionRejected && alertsOn;
    event.ports[0]?.postMessage(active ? [...notificationTargets.keys()] : []);
    return;
  }
  if (event.data?.type === "notification-handoff") {
    if (!token && !ui.pair.hidden) {
      ui.pairFeedback.textContent = "O aviso do Clodagy foi aberto em outra janela. Volte à sessão original pelo seletor de aplicativos.";
    }
    return;
  }
  if (!token || !linkVerified || connectionRejected || !alertsOn || event.data?.type !== "notification") return;
  const id = consumeNotification(event.data.tag);
  if (id === undefined) return;
  if (id === notificationTestTarget) {
    const stayed = section === "dashboard" && selected === null;
    if (!stayed) switchPage("dashboard");
    ui.testAlertHint.hidden = false;
    ui.testAlertHint.textContent = stayed ? "Notificação de teste aberta. Você continua no painel."
      : "Notificação de teste aberta. Você voltou ao painel.";
    return;
  }
  if (id && taskIndex.has(id)) {
    switchPage("tasks");
    selectTask(id);
  } else switchPage("pending");
});
document.addEventListener("visibilitychange", () => {
  clearTimeout(refresh.next);
  if (!document.hidden) syncNotificationPermission();
  if (!document.hidden && !ui.pair.hidden) renderRecentLinks();
  else if (!document.hidden) refresh();
  else if (alertsOn) refresh.next = setTimeout(refresh, pollDelay());
});
window.addEventListener("online", refresh);
window.addEventListener("offline", () => connected("error", "Reconectando…"));
window.addEventListener("beforeinstallprompt", (event) => {
  event.preventDefault();
  installPrompt = event;
});
if (installedWindow) ui.install.hidden = true;
let appInstalled = false;
window.addEventListener("appinstalled", () => {
  appInstalled = true;
  installPrompt = null;
  ui.install.hidden = ui.installHint.hidden = true;
});
function manualInstallHint() {
  const ua = navigator.userAgent;
  const appleMobile = /iPhone|iPad|iPod/i.test(ua) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  if (appleMobile) {
    return "No Safari do iPhone ou iPad, toque em Compartilhar e escolha Adicionar à Tela de Início. Se a opção não aparecer, continue usando o link privado no navegador.";
  }
  if (isFirefoxAndroid()) {
    return "No Firefox para Android, abra o menu ⋮ e escolha Instalar ou Adicionar à tela inicial. Se a opção não aparecer, continue usando o link privado no navegador.";
  }
  if (/Android/i.test(ua) && /Chrome|Chromium/i.test(ua)) {
    return "No Chrome para Android, abra o menu ⋮ e escolha Instalar app ou Adicionar à tela inicial. Se a opção não aparecer, continue usando o link privado no navegador.";
  }
  return "Abra o menu do navegador e procure Instalar aplicativo ou Adicionar à tela inicial. No iPhone ou iPad, use Compartilhar e Adicionar à Tela de Início. Se a opção não aparecer, continue usando o link privado no navegador.";
}
ui.install.addEventListener("click", async () => {
  const prompt = installPrompt;
  installPrompt = null;
  if (prompt) {
    try {
      await prompt.prompt();
      const choice = await prompt.userChoice;
      if (choice?.outcome === "accepted") {
        if (!appInstalled) {
          ui.installHint.hidden = false;
          ui.installHint.textContent = "Solicitação aceita pelo navegador. Aguarde a confirmação de instalação.";
        }
        return;
      }
    } catch {}
  }
  ui.installHint.hidden = false;
  ui.installHint.textContent = manualInstallHint();
});

// Each origin has its own list. Keep bearer tokens out of localStorage, the
// manifest and the DOM. A saved link still grants access to anyone using this profile.
const maxRecentLinks = 3;
const rememberHint = ui.rememberHint.textContent;
const saveHint = ui.saveLinkHint.textContent;
const storageUnavailable = "Não foi possível acessar os links recentes neste navegador.";
let pairingAttempt = 0;

function recentLinks(edit) {
  return new Promise((resolve, reject) => {
    if (!crypto.subtle) return reject();
    const open = indexedDB.open("clodagy-mobile", 1);
    open.onupgradeneeded = () => open.result.createObjectStore("links", {keyPath:"id"});
    open.onerror = open.onblocked = () => reject();
    open.onsuccess = () => {
      const db = open.result;
      const tx = db.transaction("links", edit ? "readwrite" : "readonly");
      db.close();
      const store = tx.objectStore("links");
      const read = store.getAll();
      let result;
      read.onsuccess = () => {
        const links = read.result.sort((a, b) => b.used - a.used);
        result = edit ? edit(store, links) : links;
      };
      tx.oncomplete = () => resolve(result);
      tx.onabort = () => reject();
    };
  });
}

async function linkId(bytes) {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return btoa(String.fromCharCode(...new Uint8Array(digest)));
}

async function updateSavedLink(session, action) {
  ui.saveLink.disabled = true;
  try {
    const bytes = new TextEncoder().encode(session);
    const id = await linkId(bytes);
    let entry;
    if (action === "save") {
      const key = await crypto.subtle.generateKey({name:"AES-GCM", length:256}, false, ["encrypt", "decrypt"]);
      const iv = crypto.getRandomValues(new Uint8Array(12));
      const encrypted = await crypto.subtle.encrypt({name:"AES-GCM", iv}, key, bytes);
      entry = {id, key, iv, encrypted};
    }
    const saved = await recentLinks((store, links) => {
      if (action === "forget") {
        store.delete(id);
        return false;
      }
      if (token !== session) return false;
      const known = links.find(link => link.id === id);
      if (!known && !entry) return false;
      store.put({...(entry || known), used:Date.now()});
      if (!known && links.length >= maxRecentLinks) store.delete(links.at(-1).id);
      return true;
    });
    if (token !== session) return;
    ui.saveLink.setAttribute("aria-checked", String(saved));
    ui.saveLinkHint.textContent = saveHint;
    ui.saveLink.disabled = false;
  } catch {
    if (token !== session) return;
    ui.saveLinkHint.textContent = storageUnavailable;
    ui.saveLink.disabled = action === "touch";
    if (action === "save" && section === "tasks") {
      feedback = {fromList:true, error:true, text:"Conectado, mas não foi possível lembrar o link neste aparelho."};
      updateActions();
    }
  }
}

ui.saveLink.addEventListener("click", () => {
  updateSavedLink(token, ui.saveLink.getAttribute("aria-checked") === "true" ? "forget" : "save");
});

function connectLink(value, saveLink = false) {
  pairingAttempt++;
  const replacingSession = !!token && token !== value;
  sessionGeneration++;
  if (replacingSession) {
    clearNotificationTargets();
    clearWorkspaceView();
  }
  try { sessionStorage.setItem("clodagy-link", value); }
  catch {}
  token = value;
  linkVerified = false;
  connectionRejected = false;
  pairingPending = true;
  saveAfterPairing = saveLink;
  try { history.replaceState(appLaunch ? {appLaunch} : null, "", location.pathname); } catch {}
  ui.link.value = "";
  showPairScreen("Verificando o link…", "Conectando…");
  refresh();
}

async function reopenLink(id) {
  const attempt = ++pairingAttempt;
  try {
    const link = (await recentLinks()).find(item => item.id === id);
    if (attempt !== pairingAttempt || ui.pair.hidden) return;
    if (!link) return renderRecentLinks();
    const bytes = await crypto.subtle.decrypt({name:"AES-GCM", iv:link.iv}, link.key, link.encrypted);
    const value = new TextDecoder().decode(bytes);
    if (attempt !== pairingAttempt || ui.pair.hidden) return;
    if (!/^[a-f0-9]{32}$/.test(value) || await linkId(bytes) !== link.id) throw new Error();
    if (attempt !== pairingAttempt || ui.pair.hidden) return;
    connectLink(value);
  } catch {
    if (attempt === pairingAttempt && !ui.pair.hidden) {
      ui.pairFeedback.textContent = "Não foi possível abrir este link. Cole o link privado novamente.";
    }
  }
}

async function renderRecentLinks() {
  const attempt = pairingAttempt;
  try {
    const links = await recentLinks();
    if (attempt !== pairingAttempt || ui.pair.hidden) return;
    ui.rememberLink.disabled = false;
    ui.rememberHint.textContent = rememberHint;
    ui.recentHost.textContent = location.host;
    ui.recentList.replaceChildren();
    for (const {id, used} of links) {
      const when = new Date(used).toLocaleString("pt-BR", {dateStyle:"short", timeStyle:links.length > 1 ? "medium" : "short"});
      const open = button(null, () => reopenLink(id), "line-button");
      const copy = element("span");
      copy.append(element("strong", "Reconectar"), element("small", when));
      open.append(icon("link"), copy);
      open.setAttribute("aria-label", "Reconectar a " + location.host + ", último uso em " + when);
      const forget = button("Esquecer", async () => {
        try {
          await recentLinks(store => store.delete(id));
          await renderRecentLinks();
          (ui.recentList.querySelector("button") || ui.link).focus();
        } catch { ui.pairFeedback.textContent = storageUnavailable; }
      }, "forget-link");
      forget.setAttribute("aria-label", "Esquecer link de " + when);
      const row = element("div");
      row.append(open, forget);
      ui.recentList.append(row);
    }
    ui.recentLinks.hidden = !links.length;
  } catch {
    if (attempt !== pairingAttempt || ui.pair.hidden) return;
    ui.recentLinks.hidden = true;
    ui.rememberLink.checked = false;
    ui.rememberLink.disabled = true;
    ui.rememberHint.textContent = storageUnavailable;
  }
}

function showPairScreen(message, status = "Desconectado") {
  document.title = "Clodagy · Acesso remoto";
  document.body.classList.remove("show-detail");
  ui.pair.hidden = false;
  document.querySelector("main").hidden = true;
  ui.mainNav.hidden = ui.refresh.hidden = true;
  ui.retryConnection.hidden = !connectionRejected || !token;
  ui.retryConnection.disabled = false;
  ui.pairFeedback.textContent = message;
  connected("error", status);
}
function pairingFailed(message) {
  pairingPending = false;
  connectionRejected = true;
  sessionGeneration++;
  showPairScreen(message);
  ui.retryConnection.focus();
}
function clearWorkspaceView() {
  closeTeamReview(false);
  suspendedReviewDraft = null;
  clearTeamBoard();
  teamControl = null;
  decisionSummaries = [];
  confirmedVersions.clear();
  ui.teamDecisionStatus.textContent = "";
  selected = selectedChild = snapshot = creation = teamOptions = roomChoices = teamId = team = feedback = previousEvents = null;
  previousDecisions.clear();
  drafts.clear();
  minimized.clear();
  taskIndex.clear();
  saveMinimized();
  for (const dialog of [ui.newDialog, ui.roomDialog]) dialog.close();
  for (const node of [ui.taskList,ui.teamList,ui.teamHead,ui.teamMessages,ui.steps,ui.graph,ui.pendingList,
    ui.teamDecisions,ui.teamBatchDetail,ui.teamBatchAction,ui.teamDecisionTitle,
    ui.teamDecisionContent,ui.teamDecisionChoices,ui.teamDecisionError,ui.teamEvidenceCount,
    ui.messages,ui.stream,ui.children,ui.child,ui.activities,ui.approval,ui.computer,ui.taskName,ui.taskMeta,ui.taskStatus,
    ui.newProject,ui.newAgent,ui.template,ui.coordinator,ui.roomProject,ui.roles]) {
    node.replaceChildren();
    views.delete(node);
  }
  ui.message.value = ui.teamMessage.value = ui.filter.value = ui.roomName.value = ui.newName.value = "";
  ui.teamEvidence.value = "";
  ui.teamControlJump.hidden = true;
  teamFeedback = createError = "";
  pendingDecisionFocus = selectedStep = null;
  teamArea = "chat";
  ui.createFeedback.textContent = "";
  ui.testAlertHint.hidden = true;
  ui.testAlertHint.textContent = "";
  ui.empty.textContent = "Selecione uma tarefa para acompanhar a conversa.";
  teamDrafts.clear();
  ui.conversation.hidden = true;
  ui.listFeedback.textContent = "";
  ui.actionFeedback.textContent = "";
  ui.taskFeedback.textContent = "";
  ui.teamFeedback.textContent = "";
  ui.roomError.textContent = "";
  ui.runningTotal.textContent = "0";
  ui.pendingCount.textContent = "0";
  ui.pendingCount.hidden = true;
  ui.attentionTotal.textContent = "0";
  ui.runningFilter.hidden = true;
  runningOnly = false;
  section = "tasks";
  ui.recentHost.textContent = "";
  ui.recentList.replaceChildren();
  ui.recentLinks.hidden = true;
  document.body.classList.remove("show-detail");
}
function privateAccessRefused() {
  if (!token) return;
  pairingAttempt++;
  linkVerified = false;
  clearTimeout(refresh.next);
  if (teamFeedback === "Enviando…") teamFeedback = "Confira a sala antes de reenviar.";
  if (teamReview && ui.teamDecisionDialog.open) {
    suspendedReviewDraft = {
      team: teamReview.team,
      version: teamReview.action.version,
      evidence: ui.teamEvidence.value,
    };
    closeTeamReview(false);
  }
  ui.newDialog.close();
  ui.roomDialog.close();
  pairingFailed("Acesso à rede privada recusado. Confira o Tailscale e tente novamente.");
}
async function forgetLink(message = "Este link não foi aceito. Copie o link atual no Clodagy e tente novamente.") {
  const attempt = ++pairingAttempt;
  sessionGeneration++;
  const rejected = token;
  token = null;
  linkVerified = false;
  saveAfterPairing = false;
  connectionRejected = false;
  pairingPending = false;
  try { sessionStorage.removeItem("clodagy-link"); } catch {}
  clearNotificationTargets();
  clearWorkspaceView();
  showPairScreen(message);
  await updateSavedLink(rejected, "forget");
  if (attempt === pairingAttempt && !ui.pair.hidden) renderRecentLinks();
}
ui.retryConnection.addEventListener("click", () => {
  if (!token || !connectionRejected) return;
  pairingAttempt++;
  sessionGeneration++;
  connectionRejected = false;
  pairingPending = true;
  ui.retryConnection.disabled = true;
  ui.pairFeedback.textContent = "Verificando a conexão privada…";
  refresh();
});
ui.pair.addEventListener("submit", (event) => {
  event.preventDefault();
  pairingAttempt++;
  let url;
  try { url = new URL(ui.link.value.trim()); } catch {}
  ui.link.value = "";
  if (!url || url.origin !== location.origin || url.pathname !== "/" || url.username || url.password || url.search ||
      !/^#[a-f0-9]{32}$/.test(url.hash)) {
    ui.pairFeedback.textContent = "Use o link privado completo deste mesmo computador.";
    renderRecentLinks();
    return;
  }
  connectLink(url.hash.slice(1), ui.rememberLink.checked);
});
preferences();
initializeNotificationPermission();
if (token) {
  renderShell();
  refresh();
} else {
  showPairScreen("");
  renderRecentLinks();
}
