use phoenix_runtime::Look;
use plugin_harness::{
   App,
   scenario,
};

/// The lines on the loading screen, and whether Discord's stay among them.
fn shown(app: &App) -> Option<(Vec<String>, bool)> {
   let looks = app.looks();
   match &looks[..] {
      [] => None,
      [Look::LoadingLines { lines, keep }] => Some((lines.clone(), *keep)),
      looks => panic!("one set of lines at most, not {looks:?}"),
   }
}

scenario!(starts_with_the_lines_about_doro, |app| {
   let (lines, keep) = shown(app).unwrap();
   assert_eq!(lines.len(), 14);
   assert!(lines.iter().all(|line| line.contains("Doro")));
   assert!(!keep);
});

scenario!(puts_each_line_of_yours_on_its_own, |app| {
   app.setting("own").text("  one\n\ntwo \n");
   app.setting("doro").switch(false);
   app.setting("discord").switch(true);
   let lines = vec!["one".to_owned(), "two".to_owned()];
   assert_eq!(shown(app), Some((lines, true)));
});

scenario!(leaves_discords_lines_when_there_are_none, |app| {
   app.setting("doro").switch(false);
   assert_eq!(shown(app), None);
});
