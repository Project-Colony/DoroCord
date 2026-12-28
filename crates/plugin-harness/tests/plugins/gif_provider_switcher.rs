use phoenix_runtime::Control;
use plugin_harness::{
   App,
   scenario,
};

/// The provider the settings page shows.
fn shown(app: &App) -> String {
   let page = phoenix_runtime::plugins()
      .into_iter()
      .find(|plugin| plugin.name == "gif-provider-switcher")
      .expect("the plugin is listed")
      .settings;
   match page.into_iter().next().expect("a setting").control {
      Control::Select { chosen, .. } => chosen,
      other => panic!("{other:?} as {}", app.host()),
   }
}

scenario!(
   moves_an_earlier_versions_pick_into_the_setting,
   storage = Some(r#"{"picked":"Klipy"}"#),
   |app| {
      assert_eq!(shown(app), "klipy");
      app.setting("provider").pick("giphy");
      app.restart();
      assert_eq!(shown(app), "giphy");
   }
);
