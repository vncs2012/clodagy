"use strict";

// The invite lives in this page only. Never load or overwrite the owner's panel credentials.
let token = location.hash.slice(1);
history.replaceState(null, "", "/sala");
const byId = id => document.getElementById(id);
const field = byId("text");
const list = byId("messages");
let sending = false;
let reading;
let timer;
let previous;
let expiryTimer;

function element(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
}

function closeRoom(message) {
  token = "";
  clearTimeout(timer);
  clearTimeout(expiryTimer);
  byId("room").replaceChildren();
  byId("room").hidden = true;
  byId("live").hidden = true;
  byId("notice").textContent = message;
  byId("notice").hidden = false;
}

function renderComments(comments) {
  const signature = JSON.stringify(comments);
  if (previous === signature) return;
  const atEnd = !previous || list.scrollHeight - list.scrollTop - list.clientHeight < 48;
  previous = signature;
  byId("count").textContent = comments.length;
  list.replaceChildren();
  if (!comments.length) {
    list.append(element("p", "Ainda não há comentários nesta sala.", "empty"));
  }
  for (const comment of comments) {
    const item = element("article", undefined, comment.owner ? "owner" : "guest");
    const avatar = element("span", Array.from(comment.author)[0]?.toUpperCase(), "avatar");
    avatar.setAttribute("aria-hidden", "true");
    const body = element("div");
    const meta = element("div", undefined, "row");
    meta.append(element("strong", comment.author));
    if (!comment.owner) meta.append(element("span", "Convidado", "hint"));
    if (comment.time) {
      const date = new Date(comment.time * 1000);
      meta.append(element("time", date.toLocaleString("pt-BR", {dateStyle:"short", timeStyle:"short"})));
    }
    body.append(meta, element("p", comment.text));
    item.append(avatar, body);
    list.append(item);
  }
  if (atEnd) list.scrollTop = list.scrollHeight;
}

function render({title, status, steps, guest, comments}) {
  byId("room").hidden = false;
  byId("live").hidden = false;
  byId("notice").hidden = true;
  byId("title").textContent = title;
  byId("status").textContent = status;
  byId("name").textContent = guest.name;
  byId("avatar").textContent = Array.from(guest.name)[0]?.toUpperCase();
  byId("permission").textContent = guest.comment ? "Pode comentar" : "Somente leitura";
  byId("expiry").textContent = "Expira em " + Math.ceil(guest.seconds / 60) + " min";
  clearTimeout(expiryTimer);
  expiryTimer = setTimeout(() => closeRoom("Este convite expirou."), guest.seconds * 1000);
  byId("composer").hidden = !guest.comment;
  byId("progress").hidden = !steps.length;
  byId("steps").replaceChildren(...steps.map(step => {
    const li = element("li", step.role);
    li.append(element("span", step.status));
    return li;
  }));
  renderComments(comments);
}

function validate() {
  const n = Array.from(field.value).length;
  byId("length").textContent = n + " / 2.000";
  byId("send").disabled = sending || n > 2000 || !field.value.trim();
}

async function update(post = false) {
  if (!token || sending || (reading && !post)) return;
  // A background refresh must not swallow a click or overwrite a newer post.
  if (post) reading?.abort();
  const controller = new AbortController();
  if (!post) reading = controller;
  const timeout = setTimeout(() => controller.abort(), 6000);
  clearTimeout(timer);
  const text = field.value;
  sending = post;
  validate();
  try {
    const response = await fetch("/sala/api", {
      method:"POST", cache:"no-store", credentials:"omit", redirect:"error",
      headers:{"Content-Type":"application/json", Authorization:"Bearer " + token},
      body:JSON.stringify(post ? {op:"comment", text} : {op:"read"}),
      signal:controller.signal
    });
    if (!token) return;
    if ([401, 403].includes(response.status) || (!post && response.status === 409)) {
      closeRoom("Convite encerrado ou inválido. Peça um novo link ao responsável.");
      return;
    }
    const data = await response.json();
    if (!token) return;
    if (!response.ok) {
      if (post) byId("error").textContent = data.error;
      else throw new Error();
      return;
    }
    if (post) {
      if (field.value === text) field.value = "";
      byId("error").textContent = "";
    }
    render(data);
  } catch {
    if (!token || (!post && sending)) return;
    byId("notice").hidden = false;
    byId("notice").textContent = "Conexão interrompida. Tentando reconectar…";
    byId("live").hidden = true;
    byId("room").hidden = true;
    if (post) byId("error").textContent = "Envio não confirmado. Confira a discussão antes de tentar de novo.";
  } finally {
    clearTimeout(timeout);
    if (post) sending = false;
    else reading = undefined;
    if (token && !sending) {
      validate();
      timer = setTimeout(update, 2500);
    }
  }
}

field.addEventListener("input", validate);
field.addEventListener("keydown", e => {
  if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
    e.preventDefault();
    if (!byId("send").disabled) byId("composer").requestSubmit();
  }
});
byId("composer").addEventListener("submit", e => {
  e.preventDefault();
  if (!byId("send").disabled && !byId("composer").hidden) update(true);
});
document.addEventListener("visibilitychange", () => {
  if (!document.hidden) update();
});
window.addEventListener("hashchange", () => location.reload());
window.addEventListener("pagehide", () => closeRoom("Abra o convite novamente para entrar na sala."));
if (/^[a-f0-9]{32}$/.test(token)) update();
else closeRoom("Abra o link completo do convite para entrar na sala.");
