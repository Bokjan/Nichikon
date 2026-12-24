// Sent instead of the service worker of web/ with --no-service-worker. It takes the place of the one that
// a browser has, removes what that has stored, and then itself. Pages go on without a worker.
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (event) => {
  const remove = async () => {
    for (const name of await self.caches.keys()) await self.caches.delete(name);
    await self.registration.unregister();
  };
  event.waitUntil(remove());
});
