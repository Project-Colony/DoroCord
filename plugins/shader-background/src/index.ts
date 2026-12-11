// The library from crates/shader-background, pinned by web/tools/bundle-plugins.ts when
// SHADER_BACKGROUND_NATIVE_LINUX_X86_64_URL and _SHA256 are set. The library reads the active
// theme itself, and a static theme needs no gateway events, so this only loads it.
declare const SHADER_BACKGROUND_NATIVE: { url: string; sha256: string } | undefined;

if (typeof SHADER_BACKGROUND_NATIVE === "undefined") {
  throw new Error("this build has no pinned native library");
}
phoenix.native
  ?.load(SHADER_BACKGROUND_NATIVE.url, SHADER_BACKGROUND_NATIVE.sha256)
  .catch((err) => {
    phoenix.log.error("loading the native library:", err);
    // The runtime can't see this async failure, so the theme would stay plain cream unexplained.
    phoenix.ui.notify({ title: "Background not drawn", body: `The native library didn't load: ${err}` });
  });
