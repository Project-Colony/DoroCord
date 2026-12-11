// The library from crates/shader-background, pinned by web/tools/bundle-plugins.ts when
// SHADER_BACKGROUND_NATIVE_LINUX_X86_64_URL and _SHA256 are set. The library reads the active
// theme itself, and a static theme needs no gateway events. This plugin loads it and passes it
// the background dimming.
declare const SHADER_BACKGROUND_NATIVE: { url: string; sha256: string } | undefined;

if (typeof SHADER_BACKGROUND_NATIVE === "undefined") {
  throw new Error("this build has no pinned native library");
}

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
