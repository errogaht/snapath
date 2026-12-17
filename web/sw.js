// Cache only the app shell. Credentials, signalling and file data stay out of Cache Storage.
const shell = [
  "/",
  "/app.js",
  "/vendor/jsQR.js",
  "/style.css",
  "/icon.png",
  "/small.png",
  "/app.webmanifest",
];
self.addEventListener("install", (e) =>
  e.waitUntil(caches.open("shell").then((c) => c.addAll(shell))),
);
self.addEventListener("fetch", (e) => {
  if (
    e.request.method === "GET" &&
    shell.includes(new URL(e.request.url).pathname)
  )
    e.respondWith(fetch(e.request).catch(() => caches.match(e.request)));
});
