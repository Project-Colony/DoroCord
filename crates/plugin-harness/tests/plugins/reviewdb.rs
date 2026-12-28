use plugin_harness::scenario;
use serde_json::json;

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

scenario!(names_the_month_of_a_review, |app| {
   if !app.host().desktop() {
      return;
   }
   let sender = json!({"discordID": "1", "username": "pixel", "profilePhoto": null});
   app.web(
      "https://manti.vendicated.dev/api/reviewdb/users/",
      200,
      &json!({
         "reviews": [{"id": 900, "sender": sender, "comment": "hi", "timestamp": 1_796_472_000}],
         "reviewCount": 1,
         "hasNextPage": false,
      }),
   );
   app.user_action().press(app.user());

   let page = app.page();
   assert!(page.texts().contains(&"5 Dec 2026"), "{:?}", page.texts());
});
