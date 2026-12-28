use plugin_harness::scenario;

scenario!(asks_for_reviews_without_naming_the_client, |app| {
   if !app.host().desktop() {
      return;
   }
   app.user_action().press(app.user());
   // The rest are paths of Discord's API.
   let web = app
      .raw_requests()
      .into_iter()
      .filter(|request| request.url.starts_with("https://"))
      .collect::<Vec<_>>();
   assert!(!web.is_empty());
   for request in web {
      let agent = ("User-Agent".to_owned(), "Mozilla/5.0".to_owned());
      assert!(request.headers.contains(&agent), "{}", request.url);
   }
});
