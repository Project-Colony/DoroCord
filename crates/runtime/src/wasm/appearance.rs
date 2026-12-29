//! `appearance`: themes and fonts, through the platform.

use std::time::Duration;

use wasmtime::component::{
   Accessor,
   HasSelf,
   Resource,
};

use crate::{
   Face,
   LookError,
   timestamps::{
      Pattern,
      Timestamps,
   },
   wasm::{
      Guest,
      bindings::sunbird::plugin::appearance::{
         self,
         Theme,
      },
      imports::{
         flush,
         next_id,
         owner,
      },
      session::off_thread,
   },
};

/// Colors or fonts a plugin set, taken back when it drops them.
pub struct Look(u64);

impl Drop for Look {
   fn drop(&mut self) {
      if let Some(platform) = crate::platform() {
         platform.drop_look(self.0);
      }
   }
}

impl From<LookError> for appearance::LookError {
   fn from(err: LookError) -> Self {
      match err {
         LookError::NotOnThisPlatform => Self::NotOnThisPlatform,
         LookError::Failed(why) => Self::Failed(why),
      }
   }
}

fn platform() -> Result<&'static dyn crate::Platform, appearance::LookError> {
   crate::platform().ok_or(appearance::LookError::NotOnThisPlatform)
}

impl Guest {
   fn look(&mut self, look: &crate::Look) -> Result<Resource<Look>, appearance::LookError> {
      let id = next_id();
      platform()?.set_look(id, look)?;
      self
         .table
         .push(Look(id))
         .map_err(|err| appearance::LookError::Failed(err.to_string()))
   }
}

impl appearance::Host for Guest {
   fn themes(&mut self) -> Result<Vec<Theme>, appearance::LookError> {
      Ok(platform()?
         .themes()?
         .into_iter()
         .map(|theme| {
            Theme {
               file:        theme.file,
               name:        theme.name,
               description: theme.description,
               author:      theme.author,
            }
         })
         .collect())
   }

   fn apply_theme(&mut self, file: String) -> Result<Resource<Look>, appearance::LookError> {
      self.look(&crate::Look::ThemeFile(file))
   }

   fn theme_css(&mut self, css: String) -> Result<Resource<Look>, appearance::LookError> {
      self.look(&crate::Look::ThemeCss(css))
   }

   fn open_themes_folder(&mut self) -> Result<(), appearance::LookError> {
      Ok(platform()?.open_themes_folder()?)
   }

   fn fonts(&mut self) -> Result<Vec<String>, appearance::LookError> {
      Ok(platform()?.font_families()?)
   }

   fn set_fonts(
      &mut self,
      main: String,
      mono: String,
   ) -> Result<Resource<Look>, appearance::LookError> {
      self.look(&crate::Look::Fonts { main, mono })
   }

   fn set_timestamps(
      &mut self,
      formats: appearance::TimestampFormats,
   ) -> Result<Resource<Look>, appearance::LookError> {
      let parse = |format: Option<String>| {
         format
            .as_deref()
            .map(Pattern::parse)
            .transpose()
            .map_err(appearance::LookError::Failed)
      };
      self.look(&crate::Look::Timestamps(Timestamps {
         same_day: parse(formats.same_day)?,
         last_day: parse(formats.last_day)?,
         older:    parse(formats.older)?,
         tooltip:  parse(formats.tooltip)?,
      }))
   }

   fn set_loading_lines(
      &mut self,
      lines: Vec<String>,
      keep: bool,
   ) -> Result<Resource<Look>, appearance::LookError> {
      self.look(&crate::Look::LoadingLines { lines, keep })
   }

   fn set_decoration_source(
      &mut self,
      base: String,
   ) -> Result<Resource<Look>, appearance::LookError> {
      if !decoration_base(&base) || !self.plugin.permissions.fetch(&base) {
         return Err(appearance::LookError::Failed(
            "the address needs the http grant, https and a / at its end".to_owned(),
         ));
      }
      self.look(&crate::Look::DecorationSource { base })
   }

   fn decoration_number(
      &mut self,
      source: Resource<Look>,
      name: String,
   ) -> Result<u64, appearance::LookError> {
      let failed = |why: &str| appearance::LookError::Failed(why.to_owned());
      if !decoration_name(&name) {
         return Err(failed("the name needs letters, digits and _"));
      }
      let look = self
         .table
         .get(&source)
         .map_err(|err| failed(&err.to_string()))?
         .0;
      platform()?
         .name_decoration(look, &name)
         .then(|| crate::decoration_number::of(&name))
         .ok_or_else(|| failed("this is not the decoration source in use"))
   }

   fn restart(&mut self) -> Result<(), appearance::LookError> {
      flush(Duration::from_secs(2));
      Ok(platform()?.restart()?)
   }
}

/// Whether `name` is a plain file name, with or without the `a_` of an animated
/// picture.
fn decoration_name(name: &str) -> bool {
   let plain = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_';
   (1..=128).contains(&name.len()) && name != "a_" && name.bytes().all(plain)
}

/// Whether a file name behind `base` makes an address of a file under it.
fn decoration_base(base: &str) -> bool {
   base.starts_with("https://")
      && base.ends_with('/')
      && !base.contains(['?', '#', '@', '\\'])
      && base.bytes().all(|byte| byte.is_ascii_graphic())
}

impl appearance::HostLook for Guest {
   fn drop(&mut self, look: Resource<Look>) -> wasmtime::Result<()> {
      self.table.delete(look)?;
      Ok(())
   }
}

impl<T: Send> appearance::HostWithStore<T> for HasSelf<Guest> {
   async fn import_font(accessor: &Accessor<T, Self>) -> Result<bool, appearance::LookError> {
      let plugin = owner(accessor);
      let name = plugin.name.clone();
      off_thread(&plugin, move || Ok(platform()?.import_font(&name)?))
         .await
         .ok_or_else(|| appearance::LookError::Failed("no thread".to_owned()))?
   }

   async fn set_face(
      accessor: &Accessor<T, Self>,
      face: appearance::Face,
   ) -> Result<(), appearance::LookError> {
      let plugin = owner(accessor);
      let name = plugin.name.clone();
      let face = match face {
         appearance::Face::Discord => Face::Discord,
         appearance::Face::System => Face::System,
         appearance::Face::Imported => Face::Imported,
      };
      off_thread(&plugin, move || Ok(platform()?.set_face(&name, face)?))
         .await
         .ok_or_else(|| appearance::LookError::Failed("no thread".to_owned()))?
   }
}

#[test]
fn a_decoration_source_is_one_folder_of_one_host() {
   for name in ["0f3a", "a_0f3a", "0F_3a"] {
      assert!(decoration_name(name), "{name}");
   }
   for name in ["", "a_", "../x", "a@b", "a%2Fb", "0f3a.png"] {
      assert!(!decoration_name(name), "{name}");
   }
   assert!(decoration_base("https://pictures.example/"));
   for base in [
      "http://pictures.example/",
      "https://pictures.example",
      "https://pictures.example/?x=/",
      "https://a@pictures.example/",
      "https://pictures.example/ /",
   ] {
      assert!(!decoration_base(base), "{base}");
   }
}
