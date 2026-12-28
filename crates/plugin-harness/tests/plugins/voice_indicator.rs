use phoenix_runtime::Decoration;
use plugin_harness::{
   App,
   Change,
   Channel,
   Event,
   Host,
   Server,
   User,
   scenario,
};

const SPEAKER: &str = "\u{1F50A}";
const STRUCK: &str = "\u{1F507}";

fn beside(app: &App, spot: Decoration, user: u64) -> Vec<String> {
   app.decorations(spot, user)
      .iter()
      .map(|drawn| drawn.text())
      .collect()
}

scenario!(marks_someone_while_they_are_in_voice, |app| {
   let user = app.user().id();

   app.change(Change::Voice {
      user,
      channel: Some(500),
   });
   assert_eq!(beside(app, Decoration::MemberName, user), [SPEAKER]);
   assert_eq!(beside(app, Decoration::AuthorName, user), [SPEAKER]);

   app.change(Change::Voice {
      user,
      channel: None,
   });
   assert_eq!(beside(app, Decoration::MemberName, user), [""; 0]);
});

scenario!(strikes_the_speaker_for_a_muted_microphone, |app| {
   let user = app.user().id();

   app.change(Change::VoiceMuted { user, channel: 500 });

   assert_eq!(beside(app, Decoration::MemberName, user), [STRUCK]);
});

scenario!(draws_only_where_it_is_switched_on, |app| {
   let user = app.user().id();
   app.change(Change::Voice {
      user,
      channel: Some(500),
   });

   app.setting("memberList").switch(false);

   assert_eq!(beside(app, Decoration::MemberName, user), [""; 0]);
   assert_eq!(beside(app, Decoration::AuthorName, user), [SPEAKER]);
});

scenario!(draws_only_in_the_member_list_with_headers_off, |app| {
   let user = app.user().id();
   app.change(Change::Voice {
      user,
      channel: Some(500),
   });

   app.setting("messageHeaders").switch(false);

   assert_eq!(beside(app, Decoration::MemberName, user), [SPEAKER]);
   assert_eq!(beside(app, Decoration::AuthorName, user), [""; 0]);
});

scenario!(draws_again_once_switched_back_on, |app| {
   let user = app.user().id();
   app.change(Change::Voice {
      user,
      channel: Some(500),
   });

   app.setting("memberList").switch(false);
   app.setting("memberList").switch(true);

   assert_eq!(beside(app, Decoration::MemberName, user), [SPEAKER]);
});

scenario!(keeps_a_place_switched_off_after_a_restart, |app| {
   let user = app.user().id();
   app.setting("memberList").switch(false);

   app.restart();
   app.change(Change::Voice {
      user,
      channel: Some(500),
   });

   assert_eq!(beside(app, Decoration::MemberName, user), [""; 0]);
   assert_eq!(beside(app, Decoration::AuthorName, user), [SPEAKER]);
});

scenario!(forgets_server_voice_on_a_reconnect_but_not_calls, |app| {
   let (in_server, in_call) = (app.user().id(), app.user().id());
   app.change(Change::Streaming {
      user:    in_server,
      server:  Some(app.server().id()),
      channel: 500,
   });
   app.change(Change::Streaming {
      user:    in_call,
      server:  None,
      channel: 501,
   });

   app.change(Change::Presences);

   assert_eq!(beside(app, Decoration::MemberName, in_server), [""; 0]);
   assert_eq!(beside(app, Decoration::MemberName, in_call), [SPEAKER]);
});

fn joins(app: &App, server: Server, channel: Channel, user: User) {
   app.gateway_json(
      Event::VoiceStateUpdate,
      &format!(
         r#"{{"guild_id":"{}","channel_id":"{}","user_id":"{}"}}"#,
         server.id(),
         channel.id(),
         user.id()
      ),
   );
}

scenario!(lists_who_is_in_hidden_voice_channels, |app| {
   let (server, elsewhere) = (app.server(), app.server());
   let (open, hidden) = (server.channel(), server.channel().hidden());
   let users: [User; 4] = std::array::from_fn(|_| app.user());
   joins(app, server, open, users[0]);
   joins(app, server, hidden, users[1]);
   joins(app, server, hidden, users[2]);
   joins(app, elsewhere, elsewhere.channel().hidden(), users[3]);

   app.server_actions()[0].press(server);

   let title = format!("Hidden channel 1 (ID {})", hidden.id());
   let page = app.page();
   // Phones draw no markup, so they get the names as text.
   if matches!(app.host(), Host::Android | Host::Ios) {
      let names = format!("{}, {}", users[1].username(), users[2].username());
      assert_eq!(page.texts(), [format!("{title}\n{names}")]);
   } else {
      let mentions = format!("<@{}>, <@{}>", users[1].id(), users[2].id());
      assert_eq!(page.markup(), [format!("**{title}**\n{mentions}")]);
   }
});

scenario!(names_people_discord_has_not_loaded, |app| {
   let server = app.server();
   let hidden = [server.channel().hidden(), server.channel().hidden()];
   // Nobody the cache knows: one named by the event, one not.
   app.gateway_json(
      Event::VoiceStateUpdate,
      &format!(
         r#"{{"guild_id":"{}","channel_id":"{}","user_id":"70","member":{{"nick":null,
            "user":{{"id":"70","username":"ada","global_name":"*Ada*"}}}}}}"#,
         server.id(),
         hidden[0].id()
      ),
   );
   app.gateway_json(
      Event::VoiceStateUpdate,
      &format!(
         r#"{{"guild_id":"{}","channel_id":"{}","user_id":"71"}}"#,
         server.id(),
         hidden[1].id()
      ),
   );

   app.server_actions()[0].press(server);

   let page = app.page();
   let [first, second] = hidden.map(Channel::id);
   if matches!(app.host(), Host::Android | Host::Ios) {
      assert_eq!(page.texts(), [format!(
         "Hidden channel 1 (ID {first})\n*Ada*\n\nHidden channel 2 (ID {second})\nID 71"
      )]);
   } else {
      // One text, since Discord reads its cache for each.
      let [list] = page.markup()[..] else {
         panic!("{:?}", page.markup());
      };
      assert!(list.starts_with(&format!(
         "**Hidden channel 1 (ID {first})**\n\\*Ada\\* <@70>\n\n**Hidden channel 2 (ID \
          {second})**\nID 71 <@71>\n\n-# "
      )));
   }
});

scenario!(says_when_discord_sent_nobody_in_a_hidden_channel, |app| {
   let server = app.server();
   joins(app, server, server.channel(), app.user());

   app.server_actions()[0].press(server);

   assert!(app.page().texts()[0].starts_with("Discord has sent nobody"));
});

scenario!(adds_no_row_with_hidden_channels_off, |app| {
   app.setting("hiddenChannels").switch(false);

   assert!(app.server_actions().is_empty());
});
