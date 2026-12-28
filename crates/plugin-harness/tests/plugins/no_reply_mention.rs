use phoenix_runtime::discord::{
   Observed,
   observe_request,
};
use plugin_harness::{
   Draft,
   scenario,
};
use serde_json::{
   Value,
   json,
};

scenario!(stops_a_reply_from_pinging, |app| {
   let sent = app
      .post(Draft::new("on it").replying_to(900))
      .expect("the reply is sent");

   assert!(!sent.pings_reply());
   assert_eq!(sent.content(), "on it");
});

// A list of allowed mentions without `parse` lets nobody in the text be
// pinged, where a message with no list pings everyone it names.
scenario!(leaves_the_other_mentions_of_a_reply_alone, |_app| {
   let url = "https://discord.com/api/v9/channels/1/messages";
   let reply = json!({"content": "ask <@5>", "message_reference": {"message_id": "900"}});
   let body = reply.to_string().into_bytes();
   let Observed::Now(action) = observe_request("POST", url, &[], &body) else {
      panic!("the reply is held");
   };

   let sent = action.outgoing(body).expect("the reply is sent");
   let sent = serde_json::from_slice::<Value>(&sent).expect("the reply is JSON");

   assert_eq!(
      sent["allowed_mentions"],
      json!({"parse": ["users", "roles", "everyone"], "replied_user": false})
   );
});
