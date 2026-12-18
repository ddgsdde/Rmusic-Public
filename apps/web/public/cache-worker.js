// Retire the browser audio worker for clients upgrading from builds that registered it.
self.addEventListener("install", event => event.waitUntil(self.skipWaiting()));
self.addEventListener("activate", event => {
  event.waitUntil(self.clients.claim().then(() => self.registration.unregister()));
});
