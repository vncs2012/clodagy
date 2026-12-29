"use strict";

// No push, polling, token or API request/response is handled here. A page
// requests a local notice with a short status, tag, and owner window ID.
function validTag(tag) {
  return typeof tag === "string" && /^clodagy-[a-z0-9-]{1,100}$/.test(tag);
}

function isRootClient(client) {
  if (!client || typeof client.url !== "string") return false;
  try {
    const url = new URL(client.url);
    return url.origin === self.location.origin && url.pathname === "/";
  } catch {
    return false;
  }
}

function isFirefoxAndroid() {
  const agent = self.navigator?.userAgent || "";
  return /Android/i.test(agent) && /Firefox/i.test(agent);
}

function notifyUnpairedWindows(windows, ownerId) {
  if (!isFirefoxAndroid()) return;
  for (const client of windows) {
    if (client.id !== ownerId && isRootClient(client)) {
      // Generic only: no notification tag, task identity, or session data.
      client.postMessage({type: "notification-handoff"});
    }
  }
}

// Reloading creates a new WindowClient. A window can claim a pending notice
// by returning its own opaque tags. The query never broadcasts the clicked
// tag, a destination, or credentials to other windows.
async function ownerAfterReload(windows, tag) {
  const matches = await Promise.all(windows.filter(isRootClient).map(client =>
    new Promise(resolve => {
      const channel = new MessageChannel();
      const finish = tags => {
        clearTimeout(timer);
        channel.port1.close();
        resolve(Array.isArray(tags) && tags.includes(tag) ? client : null);
      };
      const timer = setTimeout(() => finish(null), 650);
      channel.port1.onmessage = event => finish(event.data);
      channel.port1.onmessageerror = () => finish(null);
      try { client.postMessage({type: "notification-query"}, [channel.port2]); }
      catch { finish(null); }
    })
  ));
  const owners = matches.filter(Boolean);
  return owners.length === 1 ? owners[0] : null;
}

self.addEventListener("message", (event) => {
  if (event.data?.type !== "show-notification") return;
  const {body, tag} = event.data;
  const reply = event.ports?.[0];
  if (typeof body !== "string" || body.length > 180 || !validTag(tag) ||
      typeof event.source?.id !== "string" || !event.source.id) {
    reply?.postMessage({ok: false});
    return;
  }
  event.waitUntil((async () => {
    try {
      await self.registration.showNotification("Clodagy", {
        body,
        icon: "/icon-192.png",
        tag,
        // The only routing metadata is the opaque ID of the requesting window.
        data: {owner: event.source.id},
      });
      reply?.postMessage({ok: true});
    } catch {
      reply?.postMessage({ok: false});
    }
  })());
});

self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil((async () => {
    const tag = event.notification.tag;
    if (!validTag(tag)) return;

    const windows = await self.clients.matchAll({type: "window", includeUncontrolled: true});
    const ownerId = event.notification.data?.owner;
    let owner = null;
    if (typeof ownerId === "string" && ownerId) {
      try { owner = await self.clients.get(ownerId); } catch {}
      if (!owner && windows.length && typeof MessageChannel === "function") {
        owner = await ownerAfterReload(windows, tag);
      }
    }

    if (isRootClient(owner)) {
      // Route only to the window that requested this notification. Never use
      // the first same-origin window: it may belong to another session.
      owner.postMessage({type: "notification", tag});
      if (!owner.focused && (owner.visibilityState === "hidden" || owner.visibilityState == null)) {
        try { await owner.focus(); } catch {}
      }
      if (isFirefoxAndroid()) {
        // Firefox Android can create a regular tab while focusing a hidden
        // installed window. Recheck after focus so that tab receives only a
        // generic handoff hint if it appeared during the click.
        try {
          notifyUnpairedWindows(await self.clients.matchAll({type: "window", includeUncontrolled: true}), owner.id);
        } catch {}
      }
      return;
    }

    // Another session may be open, but no window claimed the notice.
    if (windows.length) return;

    // The original window is gone and there is no other session to disturb.
    // Opening the root carries no session token or task route. Chrome Android
    // may reuse the installed app's browsing context for this origin.
    try { await self.clients.openWindow("/"); } catch {}
  })());
});
