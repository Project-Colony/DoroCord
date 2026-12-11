// The library from crates/shader-background, pinned by web/tools/bundle-plugins.ts when
// SHADER_BACKGROUND_NATIVE_LINUX_X86_64_URL and _SHA256 are set. The library reads the active
// theme itself, and a static theme needs no gateway events. This plugin loads it, passes it
// the background dimming, and adds the Doro button that sends walker.gif walking.
declare const SHADER_BACKGROUND_NATIVE: { url: string; sha256: string } | undefined;

if (typeof SHADER_BACKGROUND_NATIVE === "undefined") {
  throw new Error("this build has no pinned native library");
}

// Doro's head, as plugins/doro draws it. Desktop fills a plugin SVG with one
// color, so the eyes are cut out of the face instead of drawn over it.
const FACE =
  '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 40 36">' +
  '<mask id="eyes"><rect width="40" height="36" fill="#fff"/><circle cx="14" cy="22" r="2"/><circle cx="26" cy="22" r="2"/></mask>' +
  '<g mask="url(#eyes)">' +
  '<path d="M3 24c0-10 8-17 17-17s17 7 17 17c0 7-6 10-17 10S3 31 3 24z" fill="#fffafc" stroke="#e7c9da" stroke-width="1.6"/>' +
  '<ellipse cx="10" cy="26" rx="3" ry="1.8" fill="#f5a9cc"/><ellipse cx="30" cy="26" rx="3" ry="1.8" fill="#f5a9cc"/>' +
  '<circle cx="20" cy="7" r="5" fill="#f29233"/><path d="M20 3c1-3 5-4 7-3-2 2-5 3-7 3z" fill="#5fae6e"/>' +
  "</g></svg>";

// Doro's cheek pink, readable on dark and light themes.
const PINK = 0xfff5a9cc;

const settings = phoenix.settings.define({
  dim: {
    type: "slider",
    title: "Background dimming",
    description: "Darkens the theme's background toward black, in percent",
    min: 0,
    max: 90,
    step: 1,
    default: 0,
    onChange: () => applyDim(),
  },
  walkButton: {
    type: "switch",
    title: "Doro button in the message box",
    description: "Doro walks along the bottom of the window, reading walker.gif from the stickers folder",
    default: true,
    onChange: (on) => syncWalkButton(on),
  },
});

// The id `load` resolved to, once the library runs.
let library: number | undefined;

function applyDim() {
  if (library === undefined) return;
  try {
    const reply = phoenix.native?.call(library, "sunbird_set_dim", String(settings.dim));
    if (reply !== "ok") phoenix.log.warn("setting the background dimming:", reply);
  } catch (err) {
    // A library pinned before sunbird_set_dim existed doesn't export it.
    phoenix.log.warn("setting the background dimming:", err);
  }
}

// Only a walk that can't start gets a notice.
function walk() {
  let error: unknown = "the native library hasn't loaded";
  if (library !== undefined) {
    try {
      const reply = phoenix.native?.call(library, "sunbird_walk");
      if (reply === "ok") return;
      error = reply;
    } catch (err) {
      // A library pinned before sunbird_walk existed doesn't export it.
      error = err;
    }
  }
  phoenix.ui.notify({ title: "Doro", body: `Doro can't walk: ${error}`, accent: PINK });
}

let removeWalkButton: (() => void) | undefined;
function syncWalkButton(on: boolean) {
  if (on && !removeWalkButton) {
    removeWalkButton = phoenix.ui.addComposerButton?.({ icon: FACE, label: "Doro", onPress: walk });
  } else if (!on && removeWalkButton) {
    removeWalkButton();
    removeWalkButton = undefined;
  }
}
syncWalkButton(settings.walkButton);

phoenix.native
  ?.load(SHADER_BACKGROUND_NATIVE.url, SHADER_BACKGROUND_NATIVE.sha256)
  .then((id) => {
    library = id;
    applyDim();
  })
  .catch((err) => {
    phoenix.log.error("loading the native library:", err);
    // The runtime can't see this async failure, so the theme would stay plain cream unexplained.
    phoenix.ui.notify({ title: "Background not drawn", body: `The native library didn't load: ${err}` });
  });
