import type { PrecacheEntry } from "serwist";
import { Serwist } from "serwist";

declare const self: ServiceWorkerGlobalScope & {
  __SW_MANIFEST: (PrecacheEntry | string)[];
};

const serwist = new Serwist({
  precacheEntries: self.__SW_MANIFEST,
  skipWaiting: true,
  clientsClaim: true,
});

serwist.addEventListeners();

const ICON = "/web-app-manifest-192x192.png";

/** Ce que le serveur envoie (`PushNotification` côté API). */
type PushPayload = {
  title?: string;
  body?: string;
  url?: string;
  tag?: string;
};

const readPayload = (event: PushEvent): PushPayload => {
  try {
    return event.data?.json() ?? {};
  } catch {
    return { body: event.data?.text() };
  }
};

// Une notification doit toujours être affichée à la réception d'un push, même sans contenu lisible.
// Celles d'un même sujet (même `tag`) se remplacent : un trajet ou un fil ne s'empile pas.
self.addEventListener("push", (event: PushEvent) => {
  const payload = readPayload(event);
  event.waitUntil(
    self.registration.showNotification(payload.title || "Liane", {
      body: payload.body || "",
      icon: ICON,
      badge: ICON,
      tag: payload.tag || "liane",
      data: { url: payload.url || "/" },
    }),
  );
});

// Toucher la notification ramène à l'application, sur l'écran concerné.
// Firefox sur Android annonce une fenêtre Liane sans l'afficher : faute de fenêtre réellement au
// premier plan, on en ouvre une.
self.addEventListener("notificationclick", (event: NotificationEvent) => {
  event.notification.close();
  const target = new URL(
    event.notification.data?.url || "/",
    self.location.origin,
  ).href;
  event.waitUntil(show(target));
});

const show = async (target: string) => {
  const shown = await focusedWindow();
  if (!shown) {
    await self.clients.openWindow(target);
    return;
  }
  if (shown.url !== target) {
    await shown.navigate(target).catch(() => self.clients.openWindow(target));
  }
};

const focusedWindow = async (): Promise<WindowClient | undefined> => {
  const windows = await self.clients.matchAll({
    type: "window",
    includeUncontrolled: true,
  });
  const open = windows.find(
    (client) => new URL(client.url).origin === self.location.origin,
  );
  const focused = await open?.focus().catch(() => undefined);
  return focused?.focused ? focused : undefined;
};
