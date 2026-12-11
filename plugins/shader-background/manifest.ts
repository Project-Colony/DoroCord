// acasamit and mantikafasi wrote the drawer this plugin loads (crates/shader-background).
export default {
  description: "Draws a theme's @shader background behind Discord's window, with a dimming slider and a walking Doro",
  version: "0.2.0",
  author: "acasamit, mantikafasi, MotherSphere",
  platform: "linux-x86_64",
  warning: "Downloads and runs native code inside Discord to draw background shaders",
  permissions: ["native"],
} satisfies Phoenix.Manifest;
