# SSH transport for OpenDAL

The source baseline is the published [russh 0.65.4](https://crates.io/crates/russh/0.65.4)
library from [upstream commit 4977b1a](https://github.com/Eugeny/russh/tree/4977b1afba8802137ac93f3e2c8bf916c35f437c/russh).
The release archive has SHA-256
`569d8c45e20c123af2fc5ecb4803fde0a98572449ba4c24ed97741d7b02fedf7`.
See [LICENSE-APACHE](LICENSE-APACHE).

The import contains all 59 Rust sources. The upstream source tree
and original manifest matched the release archive. The local manifest
uses the normalized library dependencies, disables publication and omits
example, test and benchmark targets and development dependencies.

## Local provider

Run `git diff 51681b9 -- vendor/russh` at the workspace root to see
the whole change against the source import. The build uses this directory
as a Cargo path patch. It never downloads or applies a patch at build time.

- The manifest identifies the local package as `0.65.4+rustcrypto`.
  It keeps RSA and compression, removes the native provider features and
  enables RustCrypto's `aes-gcm` and `ssh-cipher`. The feature gates in
  [lib.rs](src/lib.rs) and [helpers.rs](src/helpers.rs) follow that choice.
- [Registration](src/cipher/mod.rs) selects the two AES key sizes.
  [AES-GCM](src/cipher/gcm.rs) uses the per-direction invocation counter
  in [RFC 5647 section 7.1](https://www.rfc-editor.org/rfc/rfc5647#section-7.1).
  [ChaCha20-Poly1305](src/cipher/chacha20poly1305.rs) uses the OpenSSH
  length key and authenticates the encrypted header with the payload.
  The RustCrypto libraries implement the cryptographic primitives.
- The other 54 upstream source files are unchanged. This includes the
  [default cipher preferences](src/negotiation.rs), handshake, key exchange
  and login. The utility dependency is the upstream `russh-util` release.
- The additional [packet fixtures](src/cipher/packet_checks.rs) are
  enabled by `test-support` only in storage tests. Their expected values
  come from AsyncSSH 2.23.0 using consecutive key bytes starting at zero.
  The editor does not need Python or an SSH executable.

## Updating

Check whether OpenDAL has gained a suitable upstream provider first.
Otherwise compare the new registry archive to its lockfile checksum and
the corresponding upstream revision. Review the provider diff separately
and repeat the [source and advisory checks](../../docs/storage-ecosystem.md#ssh-transport-for-sftp).
Run `cargo test --locked -p review-storage` and the
[Windows checks](../../docs/windows.md#inspect-the-sftp-build).
Changes to the local package require review here even when the lockfile
does not change.
