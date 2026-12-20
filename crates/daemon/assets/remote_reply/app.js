// Terminator phone page. Vanilla JS, no build step. Agent text is set
// with textContent only. The device token goes in the Authorization
// header; it is kept in localStorage, never in a cookie or a URL.
"use strict";

const KEY = "terminator-remote-token";
const POLL_MS = 2500;
const $ = (id) => document.getElementById(id);
let timer = null;

function token() {
  return localStorage.getItem(KEY) || "";
}

function status(text) {
  $("status").textContent = text;
}

async function call(method, path, body) {
  const headers = { "Authorization": "Bearer " + token() };
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const response = await fetch(path, {
    method,
    headers,
    body: body === undefined ? undefined : JSON.stringify(body),
    credentials: "omit",
    cache: "no-store",
  });
  if (response.status === 401) {
    localStorage.removeItem(KEY);
    show();
  }
  return response;
}

function show() {
  const paired = token() !== "";
  $("pair").hidden = paired;
  $("list").hidden = !paired;
  $("forget").hidden = !paired;
  if (paired) {
    refresh();
  } else if (timer !== null) {
    clearTimeout(timer);
    timer = null;
  }
}

async function pair() {
  const code = $("code").value.trim();
  if (code === "") return;
  const response = await fetch("/api/pair", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ code, name: $("name").value.trim() }),
    credentials: "omit",
  });
  $("code").value = "";
  if (response.status === 429) return status("Too many tries. Wait 5 minutes.");
  if (!response.ok) return status("Wrong or expired code.");
  const data = await response.json();
  localStorage.setItem(KEY, data.token);
  status("Paired.");
  show();
}

async function refresh() {
  if (timer !== null) clearTimeout(timer);
  timer = setTimeout(refresh, POLL_MS);
  // Do not replace the list while a reply is being typed.
  if (document.activeElement && document.activeElement.classList.contains("reply-text")) return;
  try {
    const response = await call("GET", "/api/notices");
    if (response.status === 429) return status("Locked for a minute after failed tries.");
    if (!response.ok) return status("Error " + response.status);
    const data = await response.json();
    render(data.notices, data.include_text === true);
    status("Updated " + new Date().toLocaleTimeString());
  } catch (error) {
    status("Offline");
  }
}

// Peek is served only with notice text on, so its button follows that switch.
function render(notices, canPeek) {
  const list = $("list");
  list.replaceChildren();
  if (notices.length === 0) {
    const empty = document.createElement("p");
    empty.className = "empty";
    empty.textContent = "No agent is waiting.";
    list.append(empty);
    return;
  }
  for (const notice of notices) list.append(card(notice, canPeek));
}

function card(notice, canPeek) {
  const node = $("card").content.firstElementChild.cloneNode(true);
  if (notice.snoozed) node.classList.add("snoozed");
  node.querySelector(".agent").textContent = notice.agent;
  node.querySelector(".state").textContent = notice.label + (notice.snoozed ? " (snoozed)" : "");
  node.querySelector(".where").textContent = [notice.project, notice.session].filter(Boolean).join(" · ");
  node.querySelector(".text").textContent = notice.text || "";
  const peekButton = node.querySelector(".peek");
  peekButton.hidden = !canPeek;
  peekButton.addEventListener("click", () => peek(notice));
  node.querySelector(".snooze").addEventListener("click", () => act(notice, "snooze"));
  node.querySelector(".dismiss").addEventListener("click", () => act(notice, "dismiss"));
  const reply = node.querySelector(".reply");
  reply.hidden = !notice.replyable;
  const input = node.querySelector(".reply-text");
  node.querySelector(".reply-button").addEventListener("click", () => send(notice, input));
  return node;
}

async function act(notice, action) {
  const response = await call("POST", "/api/notices/" + encodeURIComponent(notice.id) + "/" + action);
  status(response.ok ? (action === "dismiss" ? "Dismissed" : "Snoozed") : "Error " + response.status);
  refresh();
}

async function send(notice, input) {
  const text = input.value;
  if (text.trim() === "") return;
  const response = await call("POST", "/api/notices/" + encodeURIComponent(notice.id) + "/reply", {
    text,
    state: notice.state,
  });
  if (response.status === 409) {
    status("The agent is no longer waiting on this notice. Nothing was typed.");
  } else if (response.ok) {
    input.value = "";
    status("Typed without Enter. Press Enter at the computer.");
  } else {
    status("Error " + response.status);
  }
  input.blur();
  refresh();
}

async function peek(notice) {
  const response = await call("GET", "/api/notices/" + encodeURIComponent(notice.id) + "/screen");
  if (!response.ok) return status("No screen: " + response.status);
  const data = await response.json();
  $("peek-title").textContent = notice.agent + " · " + notice.session;
  $("peek-text").textContent = data.text;
  $("peek").hidden = false;
  $("peek").scrollIntoView();
}

document.addEventListener("DOMContentLoaded", () => {
  $("pair-button").addEventListener("click", pair);
  $("peek-close").addEventListener("click", () => { $("peek").hidden = true; });
  $("forget").addEventListener("click", () => {
    localStorage.removeItem(KEY);
    show();
  });
  show();
});
