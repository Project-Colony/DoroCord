//! Product numbers for avatar decorations that are not Discord's.
//!
//! Discord draws a decoration by its product number (`sku_id`) and skips one
//! without, so a plugin's needs one too. [`of`] makes it from the picture's
//! name, the same on every start, since Discord keeps the user objects that
//! carry it.
//!
//! A number of Discord's opens with the time it was made. The first four bits
//! here stand for the years 2075 to 2084, so none of its own has them, and the
//! last 16 check the others, so a number someone writes is not taken for one of
//! these.

use sha2::Digest as _;

/// The four bits every number here opens with.
const HEAD: u64 = 0b0111;
/// How many digits a number with them has.
const DIGITS: usize = 19;

/// The number that stands for the picture `name`.
#[must_use]
pub fn of(name: &str) -> u64 {
   let hash = sha2::Sha256::digest(name)
      .into_iter()
      .take(8)
      .fold(0, |hash, byte| hash << 8 | u64::from(byte));
   sealed(HEAD << 44 | hash >> 20)
}

/// The 48 bits of `head` with their check behind them.
const fn sealed(head: u64) -> u64 {
   head << 16 | head.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 48
}

/// The first number of [`of`] that `text`, an address or a request's body,
/// holds. Only the end of a run of digits counts, since an escaped quote before
/// a number (`%22`) runs into it.
#[must_use]
pub fn within(text: &[u8]) -> Option<u64> {
   text
      .split(|byte| !byte.is_ascii_digit())
      .filter_map(|run| {
         let (_, digits) = run.split_at_checked(run.len().checked_sub(DIGITS)?)?;
         str::from_utf8(digits).ok()?.parse().ok()
      })
      .find(|&number: &u64| number >> 60 == HEAD && sealed(number >> 16) == number)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_name_keeps_its_number() {
      // Discord keeps these past a restart and an update.
      assert_eq!(of("0f3a"), 9_207_029_289_295_641_253);
      assert_ne!(of("0f3a"), of("a_0f3a"));
   }

   #[test]
   fn a_number_is_found_wherever_discord_writes_it() {
      let ours = of("0f3a");
      for text in [
         format!("https://cdn.discordapp.com/media/v1/collectibles-shop/{ours}/static"),
         format!("/collectibles-products/{ours}?country_code=FR"),
         format!("/skus?ids=%5B%221144058844004233369%22%2C%22{ours}%22%5D"),
         format!(r#"{{"events":[{{"sku_id":"{ours}","at":1798475000000}}]}}"#),
         format!(r#"{{"sku_ids":[1144058844004233369,{ours}]}}"#),
      ] {
         assert_eq!(within(text.as_bytes()), Some(ours), "{text}");
      }
   }

   #[test]
   fn no_other_number_is_ours() {
      let ours = of("0f3a");
      for number in [
         0,
         // Products of Discord's shop, and the newest snowflake there can be in 2075.
         1_144_058_844_004_233_369,
         1_349_849_614_198_505_602,
         0x6FFF_FFFF_FFFF_FFFF,
         // Numbers people write.
         i64::MAX.unsigned_abs(),
         u64::MAX,
         9_000_000_000_000_000_000,
         8_888_888_888_888_888_888,
         ours + 1,
         ours - 1,
      ] {
         assert_eq!(within(number.to_string().as_bytes()), None, "{number}");
      }
      assert_eq!(within(format!("{ours}0").as_bytes()), None);
      assert_eq!(within(b"no number at all"), None);
   }
}
