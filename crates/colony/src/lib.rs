//! Where this fork's releases live: the only Rust file that names the
//! repository. scripts/dorocord-linux.sh and scripts/install-discord.sh repeat
//! the base in their `site=` default; colony/guard.sh fails CI when they drift.

/// The repository, ending in `/`. A macro so `concat!` can use it.
#[macro_export]
macro_rules! repo {
   () => {
      "https://github.com/Project-Colony/DoroCord/"
   };
}

/// The latest release's download base, ending in `/`.
#[macro_export]
macro_rules! releases {
   () => {
      concat!($crate::repo!(), "releases/latest/download/")
   };
}

pub const REPO: &str = repo!();
pub const STABLE: &str = releases!();

/// DoroCord's release, which release-please writes. `CARGO_PKG_VERSION` is the
/// version of Sunbird this one is level with.
pub const VERSION: &str = include_str!("../../../colony/version.txt").trim_ascii();

/// The signed list of every other file in a release, in `sha256sum` format.
pub const SUMS: &str = "SHA256SUMS";
/// Ed25519 keys that may sign [`SUMS`], active first.
///
/// The active key is the secret `RELEASE_SIGNING_KEY` of environment `release`;
/// the offline standby allows rotation. One per line: the publish job and
/// colony/guard.sh read them with sed.
pub const KEYS: [&str; 2] = [
   "95ca3323b0c0fdbf99cc053839492a7e97c162eac1da9b225c620a82d07163fc",
   "a1e080a4e99e46be357f0269d52919b168d0dcb2667a7efd1025e6ea3aab07eb",
];

/// Checks that `sig` is a [`KEYS`] signature over `sums` and that `bytes`
/// hash to the line `sums` gives for `name`.
pub fn check(sums: &[u8], sig: &[u8], name: &str, bytes: &[u8]) -> Result<(), String> {
   let keys: Vec<[u8; 32]> = KEYS.iter().filter_map(|key| hex(key)).collect();
   check_with(&keys, sums, sig, name, bytes)
}

fn check_with(
   keys: &[[u8; 32]],
   sums: &[u8],
   sig: &[u8],
   name: &str,
   bytes: &[u8],
) -> Result<(), String> {
   use sha2::Digest as _;
   let sig = <[u8; 64]>::try_from(sig).map_err(|_| format!("{SUMS}.sig is not 64 bytes"))?;
   let sig = ed25519_dalek::Signature::from_bytes(&sig);
   // verify_strict refuses weak keys, so the all-zero placeholder never passes.
   if !keys.iter().any(|key| {
      ed25519_dalek::VerifyingKey::from_bytes(key)
         .is_ok_and(|key| key.verify_strict(sums, &sig).is_ok())
   }) {
      return Err(format!("{SUMS} is not signed with a release key"));
   }
   let want = std::str::from_utf8(sums)
      .ok()
      .and_then(|text| {
         text.lines().find_map(|line| {
            let (hash, file) = line.split_once("  ")?;
            (file.strip_prefix('*').unwrap_or(file) == name).then_some(hash)
         })
      })
      .and_then(hex::<32>)
      .ok_or_else(|| format!("{name} is not in {SUMS}"))?;
   if sha2::Sha256::digest(bytes).as_slice() == want {
      Ok(())
   } else {
      Err(format!("{name} does not match {SUMS}"))
   }
}

fn hex<const N: usize>(text: &str) -> Option<[u8; N]> {
   let text = text.as_bytes();
   if text.len() != 2 * N {
      return None;
   }
   let mut out = [0; N];
   for (byte, pair) in out.iter_mut().zip(text.chunks(2)) {
      *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
   }
   Some(out)
}

#[cfg(test)]
mod tests {
   use ed25519_dalek::{
      Signer as _,
      SigningKey,
      Verifier as _,
   };

   use super::*;

   const X_SUMS: &str =
      "2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881  a.wasm\n";

   #[test]
   fn rfc8032_test_1() {
      let key = SigningKey::from_bytes(
         &hex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60").unwrap(),
      );
      assert_eq!(
         key.verifying_key().to_bytes(),
         hex::<32>("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a").unwrap()
      );
      assert_eq!(
         key.sign(b"").to_bytes(),
         hex::<64>(
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
         )
         .unwrap()
      );
   }

   #[test]
   fn checks_signature_and_hash() {
      let key = SigningKey::from_bytes(&[7; 32]);
      let keys = [key.verifying_key().to_bytes()];
      let sig = key.sign(X_SUMS.as_bytes()).to_bytes();
      let sums = X_SUMS.as_bytes();
      assert_eq!(check_with(&keys, sums, &sig, "a.wasm", b"x"), Ok(()));
      assert!(check_with(&keys, sums, &sig, "a.wasm", b"y").is_err());
      assert!(check_with(&keys, sums, &sig, "b.wasm", b"x").is_err());
      assert!(check_with(&keys, sums, &sig[..63], "a.wasm", b"x").is_err());
      let mut tampered = sums.to_vec();
      tampered[0] ^= 1;
      assert!(check_with(&keys, &tampered, &sig, "a.wasm", b"x").is_err());
      let other = [SigningKey::from_bytes(&[8; 32]).verifying_key().to_bytes()];
      assert!(check_with(&other, sums, &sig, "a.wasm", b"x").is_err());
   }

   #[test]
   fn keys_are_hex() {
      assert!(KEYS.iter().all(|key| hex::<32>(key).is_some()));
   }

   #[test]
   fn weak_keys_fail_closed() {
      // R = the base point and s = 1 satisfy plain `verify` under the all-zero
      // key (order 4) for about one message in four.
      let mut sig = [0; 64];
      sig[0] = 0x58;
      sig[1..32].fill(0x66);
      sig[32] = 1;
      let weak = ed25519_dalek::VerifyingKey::from_bytes(&[0; 32]).unwrap();
      let forged = ed25519_dalek::Signature::from_bytes(&sig);
      let sums = (0..64)
         .map(|n| format!("{X_SUMS}{n}\n"))
         .find(|sums| weak.verify(sums.as_bytes(), &forged).is_ok())
         .expect("a message the forged signature passes");
      assert!(check_with(&[[0; 32]], sums.as_bytes(), &sig, "a.wasm", b"x").is_err());
      assert!(check(sums.as_bytes(), &sig, "a.wasm", b"x").is_err());
   }
}
