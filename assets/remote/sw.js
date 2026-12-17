"use strict";

// Notifications only. No token, chat, request or response is stored here.
self.addEventListener("notificationclick", (event) => {
  event.notification.close();
  event.waitUntil((async () => {
    const windows = await self.clients.matchAll({type: "window", includeUncontrolled: true});
    const target = windows.find((w) => new URL(w.url).pathname === "/");
    if (!target) return self.clients.openWindow("/");
    await target.focus();
    target.postMessage({type: "notification", tag: event.notification.tag});
  })());
});
