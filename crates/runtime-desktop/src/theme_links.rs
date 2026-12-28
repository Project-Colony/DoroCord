//! Only update linked and built-in themes whose bytes still match the last
//! install.

use std::{
   collections::BTreeMap,
   fs,
   io::ErrorKind,
   path::Path,
   sync::{
      Mutex,
      MutexGuard,
      PoisonError,
   },
};

use phoenix_runtime::{
   atomic_file,
   fetch::{
      self,
      Request,
   },
   repos::sha256,
   update::newer_version,
};
use phoenix_themes::{
   ThemeSpec,
   builtin,
   import::{
      self,
      ImportError,
      Imported,
   },
   load_config,
   read_contained_theme,
   theme_path,
};
use serde::{
   Deserialize,
   Serialize,
};

use crate::looks;

const LINKS_FILE: &str = "theme-links.json";

/// The `url` of a file written from a built-in theme, which follows the
/// release and is never downloaded.
const BUILT_IN: &str = "built-in";

/// Whether `url` serves built-in theme `file` from this project's `main`, where
/// the 0.7.0 README had users import the Doro themes from.
fn from_main(file: &str, url: &str) -> bool {
   let raw = colony::REPO.replace("//github.com/", "//raw.githubusercontent.com/");
   // GitHub's Raw button gives the longer form.
   url.replace("/refs/heads/main/", "/main/") == format!("{raw}main/colony/themes/{file}")
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Link {
   url:    String,
   sha256: String,
}

type Links = BTreeMap<String, Link>;

/// Taken while a theme file and its link change together, so an update can't
/// bring back a theme deleted while it downloaded.
fn turn() -> MutexGuard<'static, ()> {
   static TURN: Mutex<()> = Mutex::new(());
   TURN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A missing index is empty. Leave an unreadable one untouched.
fn read(themes: &Path) -> Option<Links> {
   let mut links = match fs::read(themes.with_file_name(LINKS_FILE))
      .and_then(|bytes| Ok(serde_json::from_slice::<Links>(&bytes)?))
   {
      Ok(links) => links,
      Err(err) if err.kind() == ErrorKind::NotFound => Links::new(),
      Err(err) => {
         log::warn!("{LINKS_FILE}: {err}");
         return None;
      },
   };
   links.retain(|_, link| link.url == BUILT_IN || link.url.starts_with("https://"));
   Some(links)
}

fn write(themes: &Path, links: &Links) {
   let saved = serde_json::to_vec_pretty(links)
      .map_err(Into::into)
      .and_then(|bytes| atomic_file::write_if_changed(&themes.with_file_name(LINKS_FILE), &bytes));
   if let Err(err) = saved {
      log::warn!("{LINKS_FILE}: {err}");
   }
}

fn record(themes: &Path, file: &str, link: Option<Link>) {
   let Some(mut links) = read(themes) else {
      return;
   };
   if let Some(link) = link {
      links.insert(file.to_owned(), link);
   } else if links.remove(file).is_none() {
      return;
   }
   write(themes, &links);
}

/// Only HTTPS imports are eligible for automatic updates.
pub fn save(themes: &Path, theme: &Imported, url: Option<&str>) -> Result<bool, ImportError> {
   let _turn = turn();
   put(
      themes,
      theme,
      url.filter(|url| url.starts_with("https://")),
   )
}

/// Writes `theme` and what it follows, for a caller that holds [`turn`].
fn put(themes: &Path, theme: &Imported, url: Option<&str>) -> Result<bool, ImportError> {
   let replaced = import::save(themes, theme)?;
   let link = url.map(|url| {
      Link {
         url:    url.to_owned(),
         sha256: sha256(theme.text.as_bytes()),
      }
   });
   record(themes, &theme.file, link);
   Ok(replaced)
}

/// Gives `file` its place in `themes` when it is a built-in theme that has
/// none yet. A file already there is the user's and stays as it is.
pub fn add_built_in(themes: &Path, file: &str) -> Result<(), String> {
   let Some(text) = builtin::text(file) else {
      return Ok(());
   };
   let _turn = turn();
   if theme_path(themes, file).is_some() {
      return Ok(());
   }
   // Saving would replace a link or a folder the user put there.
   if themes.join(file).symlink_metadata().is_ok() {
      return Err(format!(
         "{file} in the themes folder is a link or a folder, not a theme file"
      ));
   }
   put_built_in(themes, file, text)
}

fn put_built_in(themes: &Path, file: &str, text: &str) -> Result<(), String> {
   import::prepare(file, text.as_bytes())
      .and_then(|theme| put(themes, &theme, Some(BUILT_IN)))
      .map(drop)
      .map_err(|err| err.to_string())
}

/// Brings the files written from built-in themes, or imported from their link
/// before they were built in, to this release's text, except those the user
/// edited, and writes the one `themes.json` keeps on when its file is gone.
/// Runs before the saved theme loads.
pub fn refresh_built_in(home: &Path) {
   let themes = home.join("themes");
   for (file, link) in read(&themes).unwrap_or_default() {
      if (link.url == BUILT_IN || from_main(&file, &link.url))
         && let Err(err) = refresh_one(&themes, &file, &link)
      {
         log::warn!("built-in theme {file}: {err}");
      }
   }
   if let Some(file) = load_config(&home.join("themes.json")).active
      && let Err(err) = add_built_in(&themes, &file)
   {
      log::warn!("built-in theme {file}: {err}");
   }
}

fn refresh_one(themes: &Path, file: &str, link: &Link) -> Result<(), String> {
   let _turn = turn();
   let (Some(text), Ok(installed)) = (builtin::text(file), read_contained_theme(themes, file))
   else {
      return Ok(());
   };
   let linked = link.url != BUILT_IN;
   if !linked && link.sha256 == sha256(text.as_bytes()) {
      return Ok(());
   }
   // A file that has the new text already lost only its record, in a start
   // that ended between the two writes.
   if installed != text && link.sha256 != sha256(installed.as_bytes()) {
      return Ok(());
   }
   // `main` can be ahead of this release, which takes the file over once it
   // caught up.
   let version = |text: &str| ThemeSpec::parse_css(text).meta.version.unwrap_or_default();
   if linked && newer_version(&version(&installed), &version(text)) == Some(true) {
      return Ok(());
   }
   put_built_in(themes, file, text)
}

/// Removes theme `file` from `themes` and forgets its link.
pub fn delete(themes: &Path, file: &str) -> Result<(), ImportError> {
   let _turn = turn();
   import::delete(themes, file)?;
   record(themes, file, None);
   Ok(())
}

/// What `url` serves, over https (or local-network http) and without
/// Discord's session.
pub fn download(url: &str) -> Result<Vec<u8>, String> {
   let allowed = |url: &str| url.starts_with("https://") || fetch::local_http(url);
   if !allowed(url) {
      return Err("Links must use https, or http on the local network".to_owned());
   }
   let request = Request {
      url:              url.to_owned(),
      method:           "GET".to_owned(),
      headers:          Vec::new(),
      body:             None,
      follow_redirects: false,
   };
   let response =
      fetch::send_within(request, allowed).map_err(|err| format!("Downloading: {err}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Downloading: HTTP {}", response.status));
   }
   Ok(response.body)
}

/// Updates every theme whose link serves a higher `@version`. The theme
/// watcher shows the new file when that theme is on.
pub fn update_all() {
   let updated = update(&looks::themes_dir(), download);
   if !updated.is_empty() {
      phoenix_ui_desktop::notify("Themes updated", Some(&updated.join(", ")));
      crate::settings::refresh();
   }
}

fn update(themes: &Path, download: impl Fn(&str) -> Result<Vec<u8>, String>) -> Vec<String> {
   let mut updated = Vec::new();
   let links = read(themes).unwrap_or_default();
   for (file, link) in links.into_iter().filter(|(_, link)| link.url != BUILT_IN) {
      match update_one(themes, &file, &link, &download) {
         Ok(true) => updated.push(file),
         Ok(false) => {},
         Err(err) => log::info!("theme update: {file}: {err}"),
      }
   }
   updated
}

fn update_one(
   themes: &Path,
   file: &str,
   link: &Link,
   download: impl Fn(&str) -> Result<Vec<u8>, String>,
) -> Result<bool, String> {
   let unedited = || {
      read_contained_theme(themes, file)
         .ok()
         .filter(|text| sha256(text.as_bytes()) == link.sha256)
   };
   let Some(installed) = unedited() else {
      return Ok(false);
   };
   let Some(version) = ThemeSpec::parse_file(file, &installed)?.meta.version else {
      return Ok(false);
   };
   // Fetch errors can include the full URL, including a private query string.
   let bytes = download(&link.url).map_err(|_| "download failed")?;
   let mut theme = import::prepare(file, &bytes).map_err(|err| err.to_string())?;
   file.clone_into(&mut theme.file);
   let Some(listed) = theme.spec.meta.version.as_deref() else {
      return Ok(false);
   };
   if newer_version(listed, &version) != Some(true) {
      return Ok(false);
   }
   let _turn = turn();
   // It may have been edited, deleted or imported again during the download.
   let mut links = read(themes).unwrap_or_default();
   let Some(current) = links.get_mut(file) else {
      return Ok(false);
   };
   if current != link || unedited().is_none() {
      return Ok(false);
   }
   import::save(themes, &theme).map_err(|err| err.to_string())?;
   current.sha256 = sha256(theme.text.as_bytes());
   write(themes, &links);
   Ok(true)
}

#[cfg(test)]
mod tests {
   use std::path::PathBuf;

   use super::*;

   const URL: &str = "https://example.com/nord.theme.css";
   const FILE: &str = "nord.theme.css";
   const NONE: [&str; 0] = [];

   fn css(version: &str) -> String {
      format!("/**\n * @name Nord\n * @version {version}\n */\n:root {{ --bg-primary: #282a36; }}")
   }

   /// A themes folder with [`FILE`] 1.9.0 imported from `url`.
   fn imported(name: &str, url: Option<&str>) -> PathBuf {
      let home =
         std::env::temp_dir().join(format!("sunbird-theme-links-{name}-{}", std::process::id()));
      let _ = fs::remove_dir_all(&home);
      let themes = home.join("themes");
      let theme = import::prepare(FILE, css("1.9.0").as_bytes()).unwrap();
      assert!(!save(&themes, &theme, url).unwrap());
      themes
   }

   fn installed(themes: &Path) -> String {
      fs::read_to_string(themes.join(FILE)).unwrap()
   }

   fn done(themes: &Path) {
      fs::remove_dir_all(themes.parent().unwrap()).unwrap();
   }

   #[test]
   fn an_unreadable_index_survives_an_import() {
      let themes = imported("index", None);
      let index = themes.with_file_name(LINKS_FILE);
      fs::write(&index, "broken").unwrap();
      let theme = import::prepare(FILE, css("2.0.0").as_bytes()).unwrap();
      save(&themes, &theme, Some(URL)).unwrap();
      assert_eq!(fs::read_to_string(index).unwrap(), "broken");
      done(&themes);
   }

   #[test]
   fn takes_only_a_higher_version() {
      let themes = imported("version", Some(URL));
      for served in ["1.9.0", "1.8.9", "soon"] {
         let served = css(served).replace("282a36", "000000");
         assert_eq!(update(&themes, |_| Ok(served.clone().into_bytes())), NONE);
      }
      for served in ["<html></html>", "/** @version 2.0.0 */ body { color: red }"] {
         assert_eq!(update(&themes, |_| Ok(served.as_bytes().to_vec())), NONE);
      }
      assert_eq!(update(&themes, |_| Err("offline".to_owned())), NONE);
      assert_eq!(installed(&themes), css("1.9.0"));

      // Twice, as the link has to hold for the file the first one saved.
      for version in ["1.10.0", "2.0.0"] {
         let updated = update(&themes, |url| {
            assert_eq!(url, URL);
            Ok(css(version).into_bytes())
         });
         assert_eq!(updated, [FILE]);
         assert_eq!(installed(&themes), css(version));
      }
      done(&themes);
   }

   #[test]
   fn leaves_an_edited_theme_alone() {
      let themes = imported("edited", Some(URL));
      let edited = css("1.9.0").replace("282a36", "101010");
      // Edited while the update downloads, then before one starts.
      let updated = update(&themes, |_| {
         fs::write(themes.join(FILE), &edited).unwrap();
         Ok(css("2.0.0").into_bytes())
      });
      assert_eq!(updated, NONE);
      assert_eq!(
         update(&themes, |_| panic!("downloaded an edited theme")),
         NONE
      );
      assert_eq!(installed(&themes), edited);
      done(&themes);
   }

   #[test]
   fn a_theme_deleted_during_its_update_stays_deleted() {
      let themes = imported("deleted", Some(URL));
      let updated = update(&themes, |_| {
         delete(&themes, FILE).unwrap();
         Ok(css("2.0.0").into_bytes())
      });
      assert_eq!(updated, NONE);
      assert!(!themes.join(FILE).exists());
      assert_eq!(read(&themes).unwrap(), Links::new());
      done(&themes);
   }

   #[test]
   fn follows_only_the_https_link_it_came_from_last() {
      let themes = imported("local", Some("http://192.168.0.2/nord.theme.css"));
      assert_eq!(read(&themes).unwrap(), Links::new());
      let theme = import::prepare(FILE, css("1.9.0").as_bytes()).unwrap();
      save(&themes, &theme, Some(URL)).unwrap();
      assert_eq!(read(&themes).unwrap()[FILE].url, URL);
      // A local reinstall can have identical bytes but no longer follows the URL.
      let result = update(&themes, |_| {
         save(&themes, &theme, None).unwrap();
         Ok(css("2.0.0").into_bytes())
      });
      assert_eq!(result, NONE);
      assert_eq!(installed(&themes), css("1.9.0"));
      assert_eq!(read(&themes).unwrap(), Links::new());
      done(&themes);
   }

   const EVE: &str = "sb-01-eve.theme.css";
   const TACHY: &str = "sb-02-tachy.theme.css";

   /// Sunbird's home with an empty themes folder, and that folder.
   fn empty(name: &str) -> (PathBuf, PathBuf) {
      let themes = imported(name, None);
      delete(&themes, FILE).unwrap();
      (themes.parent().unwrap().to_owned(), themes)
   }

   /// Puts what an earlier release wrote for built-in theme `file`.
   fn put_earlier(themes: &Path, file: &str) -> String {
      let earlier = builtin::text(file).unwrap().replace("1.0.0", "0.9.0");
      put_built_in(themes, file, &earlier).unwrap();
      earlier
   }

   fn text(themes: &Path, file: &str) -> String {
      fs::read_to_string(themes.join(file)).unwrap()
   }

   /// How often the Themes tab lists `file`, and whether as a saved file.
   fn listed(themes: &Path, file: &str) -> Vec<bool> {
      crate::gpui_theme::list_all(themes)
         .into_iter()
         .filter(|theme| theme.file == file)
         .map(|theme| theme.saved)
         .collect()
   }

   #[test]
   fn a_built_in_theme_gets_a_file_when_used_and_comes_back_when_deleted() {
      let (_, themes) = empty("built-in");
      assert_eq!(listed(&themes, EVE), [false]);
      add_built_in(&themes, EVE).unwrap();
      assert_eq!(text(&themes, EVE), builtin::text(EVE).unwrap());
      assert_eq!(read(&themes).unwrap()[EVE].url, BUILT_IN);
      assert_eq!(listed(&themes, EVE), [true]);
      assert_eq!(listed(&themes, TACHY), [false]);
      assert_eq!(
         update(&themes, |_| panic!("downloaded a built-in theme")),
         NONE
      );
      delete(&themes, EVE).unwrap();
      assert_eq!(read(&themes).unwrap(), Links::new());
      assert_eq!(listed(&themes, EVE), [false]);
      add_built_in(&themes, FILE).unwrap();
      assert!(!themes.join(FILE).exists(), "{FILE} is not built in");
      done(&themes);
   }

   #[test]
   fn a_file_of_the_users_wins_over_the_built_in_theme_of_its_name() {
      let (home, themes) = empty("users");
      let mine = css("0.1.0");
      fs::write(themes.join(EVE), &mine).unwrap();
      let theme = import::prepare(TACHY, mine.as_bytes()).unwrap();
      // Imported over one that was built in.
      add_built_in(&themes, TACHY).unwrap();
      save(&themes, &theme, None).unwrap();
      for file in [EVE, TACHY] {
         add_built_in(&themes, file).unwrap();
         refresh_built_in(&home);
         assert_eq!(text(&themes, file), mine);
         assert_eq!(listed(&themes, file), [true]);
      }
      done(&themes);
   }

   #[cfg(unix)]
   #[test]
   fn a_link_of_the_users_is_not_replaced() {
      let (home, themes) = empty("symlink");
      let elsewhere = home.join("mine.css");
      fs::write(&elsewhere, css("0.1.0")).unwrap();
      std::os::unix::fs::symlink(&elsewhere, themes.join(EVE)).unwrap();
      assert!(add_built_in(&themes, EVE).is_err());
      assert_eq!(fs::read_link(themes.join(EVE)).unwrap(), elsewhere);
      done(&themes);
   }

   #[test]
   fn a_release_updates_only_the_built_in_themes_nobody_edited() {
      let (home, themes) = empty("release");
      put_earlier(&themes, EVE);
      let edited = put_earlier(&themes, TACHY) + "\n:root { --text-link: #fff; }";
      fs::write(themes.join(TACHY), &edited).unwrap();
      // Twice, as the record has to hold for the file the first one wrote.
      for _ in 0..2 {
         refresh_built_in(&home);
         assert_eq!(text(&themes, EVE), builtin::text(EVE).unwrap());
         assert_eq!(text(&themes, TACHY), edited);
      }
      assert_eq!(
         read(&themes).unwrap()[EVE].sha256,
         sha256(builtin::text(EVE).unwrap().as_bytes())
      );
      done(&themes);
   }

   #[test]
   fn a_release_takes_over_the_doro_themes_imported_from_their_link() {
      let (home, themes) = empty("linked");
      let folder = "https://raw.githubusercontent.com/Project-Colony/DoroCord/main/colony/themes";
      let doro = "doro-sticker-book.theme.css";
      let ours = builtin::text(doro).unwrap();
      let version = ThemeSpec::parse_css(ours).meta.version.unwrap();
      let import = |number: &str, url: &str| {
         let served = ours.replace(&version, number);
         let theme = import::prepare(doro, served.as_bytes()).unwrap();
         save(&themes, &theme, Some(url)).unwrap();
         served
      };
      let follows = || read(&themes).unwrap()[doro].url.clone();
      let link = format!("{folder}/{doro}");

      for (number, url) in [
         ("0.9.0", link.clone()),
         (&version, link.clone()),
         ("0.9.0", link.replace("/main/", "/refs/heads/main/")),
      ] {
         import(number, &url);
         refresh_built_in(&home);
         assert_eq!(text(&themes, doro), ours);
         assert_eq!(follows(), BUILT_IN);
      }

      // One from elsewhere, one newer than this release, then an edited one.
      for (number, url) in [("0.9.0", URL), ("99.0.0", &link)] {
         let served = import(number, url);
         refresh_built_in(&home);
         assert_eq!((text(&themes, doro), follows()), (served, url.to_owned()));
      }
      let edited = import("0.9.0", &link) + "\n:root { --text-link: #fff; }";
      fs::write(themes.join(doro), &edited).unwrap();
      refresh_built_in(&home);
      assert_eq!((text(&themes, doro), follows()), (edited, link));
      done(&themes);
   }

   #[test]
   fn a_start_cut_short_between_the_file_and_its_record_heals() {
      let (home, themes) = empty("cut-short");
      put_earlier(&themes, EVE);
      fs::write(themes.join(EVE), builtin::text(EVE).unwrap()).unwrap();
      refresh_built_in(&home);
      assert_eq!(
         read(&themes).unwrap()[EVE].sha256,
         sha256(builtin::text(EVE).unwrap().as_bytes())
      );
      done(&themes);
   }

   #[test]
   fn the_built_in_theme_left_on_gets_its_missing_file_back() {
      let (home, themes) = empty("missing");
      let config = home.join("themes.json");
      fs::write(&config, format!(r#"{{"active": "{EVE}"}}"#)).unwrap();
      refresh_built_in(&home);
      assert_eq!(listed(&themes, EVE), [true]);
      assert_eq!(listed(&themes, TACHY), [false]);
      done(&themes);
   }
}
