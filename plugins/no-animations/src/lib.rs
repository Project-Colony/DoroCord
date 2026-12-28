#[derive(sunbird_sdk::Settings)]
#[expect(dead_code, reason = "the host reads these switches itself")]
struct Options {
   #[setting(
      key = "messageFade",
      title = "Message fade",
      description = "Show new and deleted messages immediately instead of fading them in and out \
                     (x64 only)",
      default = true,
      tweak = NoAnimationMessageFade
   )]
   message_fade: bool,
   #[setting(
      key = "typingDots",
      title = "Typing dots",
      description = "Keep the dots still while someone types (Windows x64 only)",
      default = false,
      tweak = NoAnimationTypingDots
   )]
   typing_dots:  bool,
   #[setting(
      key = "settingsFade",
      title = "Settings fade",
      description = "Open and close Discord's settings, and server settings, at once instead of \
                     fading them. Discord's own Reduced Motion takes away their zoom and keeps \
                     this fade. Made for Linux x64. The fade may stay on other systems",
      default = false,
      tweak = NoAnimationLayerFade
   )]
   layer_fade:   bool,
}

struct NoAnimations;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Turns off various Discord animations (Desktop)",
   version: "0.3.0",
   min_sunbird: "2026.12.28.1300",
   author: "sin-ack, settings fade after Vencord's BetterSettings",
)]
impl Plugin for NoAnimations {}
