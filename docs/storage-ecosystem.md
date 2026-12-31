# Rust storage for Clip Review on Windows

**Decision report · 31 December 2026, Shanghai · Public data collected 30–31 December UTC**

**Current implementation.** [Clip Review on Windows](windows.md#connect-a-network-folder)
keeps Windows sign-in for ordinary shares. Independent SMB accounts use the
Cargo package [`smb-rs` 0.14.0](https://docs.rs/crate/smb-rs/0.14.0).
[Apache OpenDAL 0.60.0](https://docs.rs/opendal/0.60.0/opendal/) supplies
WebDAV, S3 and SFTP. The editor exposes only those three OpenDAL adapters.
The [SFTP transport](#ssh-transport-for-sftp) uses RustCrypto.
Local files and UNC paths use native handles, with [Compio](https://docs.rs/compio/0.19.2/compio/)
available for Windows offset-read comparisons.

**OpenDAL leads on breadth** with 99 named services in 69 implementation families. Its repository merged 1,599 pull requests in the review window. `object_store` ships six built-ins and reaches a larger Rust package network, with 813 direct reverse dependencies versus 209. Neither project ships a direct SMB client.

The distinction matters when a camera folder moves. The editor needs to find the same recording, preserve the cut and stop export if the original is gone. A library can support dozens of clouds while still lacking a direct SMB client or the ability to inspect the exact Windows handle being decoded.

The package comparisons below describe the research snapshot. Versions
in the [dependency lock](../Cargo.lock) may differ. For example, the survey
covers Tokio 1.55.1 and the current build uses 1.54.1.

[Package metrics and source queries](storage-ecosystem/packages.csv) · [All 99 OpenDAL service entries](storage-ecosystem/opendal-services.csv) · [How the counts were derived](#evidence-and-counting-rules) · [Repeat the counts in Windows PowerShell](#repeat-the-counts-in-windows-powershell)

## Which library covers which storage?

| Library and release | Shipping coverage | SMB on Windows | Best fit here |
| --- | --- | --- | --- |
| [OpenDAL 0.60.0](https://docs.rs/crate/opendal/0.60.0/features) | **99** named services across **69** implementation families | No direct SMB service. Local adapters could use an OS path, subject to UNC and identity tests. | Broad provider coverage, including S3, WebDAV and SFTP |
| [`object_store` 0.14.3](https://docs.rs/crate/object_store/0.14.3/source/src/parse.rs#66) | **6** built-ins including memory | No direct SMB service. Local paths need validation. | Cloud objects and the Arrow ecosystem |
| [RemoteFS 1.2.1](https://docs.rs/crate/remotefs/1.2.1/source/README.md) | **8** separately published clients, **6** with an async implementation | The SMB adapter uses blocking WNet on Windows | Remote directory browsing and transfers |
| [Fusio 0.6.1](https://docs.rs/crate/fusio/0.6.1/source/src/impls/) | **4** storage families from **6** filesystem implementations | OS path through the local backend | Reference for buffer ownership and offset reads |
| [`vfs` 0.13.0](https://docs.rs/crate/vfs/0.13.0/source/README.md) | **2** async storage types plus **2** wrappers. One additional synchronous source. | OS path through the physical filesystem | Lightweight fixtures and path composition |
| [`smb` 0.13.0](https://docs.rs/smb/0.13.0/smb/resource/file_util/trait.ReadAt.html) | **1** protocol family, SMB2/3 | Direct async client | Longer release history for evaluating direct SMB |
| [`smb-rs` 0.14.0](https://docs.rs/crate/smb-rs/0.14.0) | **1** protocol family, separate fork | Direct async client | Selected for independent signed sessions. Monitor adoption and upstream changes |
| [Compio 0.19.2](https://docs.rs/compio/0.19.2/compio/) and [Tokio 1.55.1](https://docs.rs/tokio/1.55.1/tokio/fs/) | Both are runtimes with local file APIs. Provider counts do not apply. | OS-managed UNC or mapped paths | Compio for positioned I/O, Tokio when required by a client |

### What a default build includes

On Windows, with no other dependency enabling extra features, **OpenDAL starts with one service and `object_store` with two**. OpenDAL always registers [memory](https://docs.rs/crate/opendal-core/0.60.0/source/src/services/mod.rs#18). Its [defaults](https://docs.rs/crate/opendal/0.60.0/source/Cargo.toml#50) include a Tokio executor, HTTP transport and layers. Local Fs, Compfs and S3 each need their own service feature. The [`object_store` defaults](https://docs.rs/crate/object_store/0.14.3/source/Cargo.toml#85) give [local files and memory](https://docs.rs/crate/object_store/0.14.3/source/src/parse.rs#210). AWS, Azure, GCP and HTTP are optional.

[RemoteFS](https://docs.rs/crate/remotefs/1.2.1/source/Cargo.toml#53) has separate async and Tokio features. Enabling one cannot add an async implementation to a blocking client. [Compio](https://docs.rs/crate/compio/0.19.2/source/Cargo.toml#116) exposes file operations through `fs` and directory operations through `fs-dir`. For a disk-conscious trial, enable only the features the test will exercise and reuse one build directory.

### What the smaller counts include

- **`object_store`** ships local disk, memory, Amazon S3, Azure, Google Cloud Storage and HTTP(S). An additional URL spelling or S3 endpoint uses the same implementation. Its [related projects](https://docs.rs/crate/object_store/0.14.3/source/README.md) include an OpenDAL bridge and separately maintained HDFS support.
- **RemoteFS** provides the contract. I checked all eight 1.2.1 client packages. [S3](https://docs.rs/crate/remotefs-aws-s3/1.2.1/source/src/), [FTP/FTPS](https://docs.rs/crate/remotefs-ftp/1.2.1/source/src/), [GCS](https://docs.rs/crate/remotefs-gcs/1.2.1/source/src/), [Kubernetes](https://docs.rs/crate/remotefs-kube/1.2.1/source/src/), [SSH with SFTP/SCP](https://docs.rs/crate/remotefs-ssh/1.2.1/source/src/) and [WebDAV](https://docs.rs/crate/remotefs-webdav/1.2.1/source/src/) each provide an `AsyncRemoteFs` implementation. [Memory](https://docs.rs/crate/remotefs-memory/1.2.1/source/src/) and [SMB](https://docs.rs/crate/remotefs-smb/1.2.1/source/src/lib.rs) provide blocking implementations. The [core API docs](https://docs.rs/crate/remotefs/1.2.1/source/src/lib.rs#24) list six packages. The release README and published packages also include GCS and memory.
- **Fusio** [describes itself as a preview](https://docs.rs/crate/fusio/0.6.1/source/README.md#22). It implements disk three ways, using Tokio, Monoio or Tokio with io_uring. The remaining three are memory, S3 and browser OPFS. Its [HTTP module](https://docs.rs/crate/fusio/0.6.1/source/src/impls/remotes/http/mod.rs) supplies transport. OPFS targets WebAssembly.
- **`vfs`** includes physical storage and memory. Alternate roots and overlays delegate to other filesystems. Embedded assets are synchronous. The [async feature](https://docs.rs/crate/vfs/0.13.0/source/Cargo.toml#46) still enables [discontinued `async-std`](https://docs.rs/async-std/latest/async_std/), which adds migration risk.

## What OpenDAL actually covers

The [published feature list](https://docs.rs/crate/opendal/0.60.0/features) contains **101** flags beginning with `services-`. [The manifest](https://docs.rs/crate/opendal/0.60.0/source/Cargo.toml#104) has two duplicates for counting purposes. `huggingface` maps to `hf` and the two Redis TLS choices share a backend. That gives **99** names, independently matched to [99 registration calls](https://docs.rs/crate/opendal/0.60.0/source/src/lib.rs#120).

Of those names, **31** use the [same S3 package](https://docs.rs/crate/opendal-service-s3/0.60.0/source/src/lib.rs#69), including S3 itself, R2, MinIO, Ceph RGW and Wasabi. Counting that group once gives **69** implementation families, comprising 68 service crates plus memory in `opendal-core`. Separate implementations of one provider, such as GCS and GCS gRPC, can still count separately. One vendor can therefore contribute multiple implementation packages.

| Source-level capability | Named entries | Implementation families | Consequence |
| --- | ---: | ---: | --- |
| Stat, list and read | 81 | 51 | Potential folder browsers |
| Same three, depending on configuration | 1 | 1 | [Redis](https://docs.rs/crate/opendal-service-redis/0.60.0/source/src/backend.rs#247) supports listing outside cluster mode |
| Stat and read, no listing | 16 | 16 | Can look up a known key. [HTTP](https://docs.rs/crate/opendal-service-http/0.60.0/source/src/backend.rs#156) needs a separate catalogue for browsing. |
| Stat and list, no reads | 1 | 1 | [DBFS](https://docs.rs/crate/opendal-service-dbfs/0.60.0/source/src/backend.rs#206) cannot serve frames through this release |
| **Total** | **99** | **69** | All targets and optional features combined |

The catalogue includes [Linux-only HF3FS and WebAssembly-only OPFS](https://docs.rs/crate/opendal/0.60.0/source/src/lib.rs#225), storage engines, caches and memory stores. It includes no general-purpose SMB service. Azure Files through the [Azure API](https://docs.rs/crate/opendal-service-azfile/0.60.0/source/src/reader.rs) is a separate integration.

### What happens when a decoder requests a small range?

I inspected all 69 reader implementations at their published versions. This describes where each reader applies the requested offset. It cannot tell us how many bytes a particular server actually sends.

| Reader behavior | Families | With unconditional stat, list and read |
| --- | ---: | ---: |
| Uses OpenDAL's positioned reader | 5 | 4 |
| Passes a range or offset into a request or a lower read path | 40 | 35 |
| Retrieves a value, then slices it locally | 21 | 10 |
| Can take different paths for an ordinary blob or server fallback | 2 | 2 |
| Does not read | 1 | 0 |
| **Total** | **69** | **51** |

For example, [Cloudflare KV](https://docs.rs/crate/opendal-service-cloudflare-kv/0.60.0/source/src/reader.rs#56) gets the value before slicing. In memory a slice may be cheap. On a network this pattern can turn a small seek into a large transfer. [GitHub](https://docs.rs/crate/opendal-service-github/0.60.0/source/src/reader.rs#62) can slice a full response if the server ignores a range, while [Git](https://docs.rs/crate/opendal-service-git/0.60.0/source/src/reader.rs#227) handles ordinary blobs and LFS separately. **39 families** combine the three folder operations with one of the first two read paths. This is a shortlist for further checks, without a speed or Windows compatibility guarantee.

For object replacement, 13 families declare conditional reads with `If-Match`. Seven declare reads of a specific version unconditionally, with an eighth, [S3](https://docs.rs/crate/opendal-service-s3/0.60.0/source/src/backend.rs#1264), outside Express mode. The sets overlap. Check the actual operator and endpoint before using either feature to pin a read.

The [service inventory](storage-ecosystem/opendal-services.csv) maps every entry to its Cargo feature, implementation package, declaration, reader source and package checksum. Deduplicate by `implementation_package` to count families. The seven group labels are editorial categories for navigating the list.

## Are they actively maintained?

**Seven of nine repositories were active in the review window.** Both Apache projects shipped stable releases in December. Fusio and `vfs` had no default-branch commits, merged pull requests or stable releases during the period. All nine repositories were unarchived when checked.

| Package | Stable release date | Releases, 90d | Last default commit | Commits, 90d | Source commits, 90d | Merged PRs, 90d | Assessment |
| --- | --- | ---: | --- | ---: | ---: | ---: | --- |
| [OpenDAL](https://github.com/apache/opendal) | Dec 8 | 3 | Dec 30 | 1,601 | [32](https://api.github.com/repos/apache/opendal/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=core%2Fsrc) | 1,599 | Active across a large repository |
| [`object_store`](https://github.com/apache/arrow-rs-object-store) | Dec 13 | 1 | Dec 29 | 40 | [28](https://api.github.com/repos/apache/arrow-rs-object-store/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=src) | 40 | Active with regular releases |
| [RemoteFS](https://github.com/veeso/remotefs-rs) | Nov 23 | 2 | Dec 7 | 69 | [5](https://api.github.com/repos/veeso/remotefs-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=crates%2Fremotefs%2Fsrc) | 9 | Active, check each adapter |
| [`remotefs-smb`](https://docs.rs/crate/remotefs-smb/1.2.1/source/CHANGELOG.md) | Nov 23 | 3 | Dec 7 | 69 | [7](https://api.github.com/repos/veeso/remotefs-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=crates%2Fremotefs-smb%2Fsrc) | 9 | Shares the RemoteFS repository |
| [Fusio](https://github.com/tonbo-io/fusio) | May 29 | 0 | May 29 | 0 | [0](https://api.github.com/repos/tonbo-io/fusio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=fusio%2Fsrc) | 0 | Quiet in this window |
| [`vfs`](https://github.com/manuel-woelker/rust-vfs) | Mar 21 | 0 | Mar 21 | 0 | [0](https://api.github.com/repos/manuel-woelker/rust-vfs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=src) | 0 | Quiet despite substantial use |
| [`smb`](https://github.com/afiffon/smb-rs) | Dec 6 | 3 | Dec 29 | 29 | [16](https://api.github.com/repos/afiffon/smb-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=crates%2Fsmb%2Fsrc) | 22 | Active, small consumer base |
| [`smb-rs`](https://github.com/JayTsu-sh/smb-rs) | Dec 17 | 1 | Dec 22 | 42 | [24](https://api.github.com/repos/JayTsu-sh/smb-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=crates%2Fsmb%2Fsrc) | 7 | Active fork, one published release |
| [Compio](https://github.com/compio-rs/compio) | Aug 18 | 0 | Dec 30 | 137 | [1](https://api.github.com/repos/compio-rs/compio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=compio%2Fsrc) | 140 | Active, newer beta and components |
| [Tokio](https://github.com/tokio-rs/tokio) | Dec 27 | 12 | Dec 30 | 272 | [176](https://api.github.com/repos/tokio-rs/tokio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=tokio%2Fsrc) | 247 | Active, includes multiple release lines |

Dates are in 2026 UTC. Each source count links to commits touching the package’s own `src` directory. That distinction matters in a workspace with many packages. Changes to shared dependencies can affect an adapter without appearing in its count.

“Active” requires work on the default branch and merged pull requests in this window. A quiet period alone does not establish abandonment. Repository totals include automation, documentation and other packages. Pull requests can merge into other branches or represent many commits.

Compio illustrates why release dates alone can mislead. The [facade](https://crates.io/api/v1/crates/compio) shipped 0.20.0-beta.2 on December 1. The [file package](https://crates.io/api/v1/crates/compio-fs) shipped 0.12.2 on December 23. The stable facade under review remains 0.19.2.

### How concentrated is the work?

The 2,190 default-branch commits show a difference that release counts miss. **OpenDAL had 118 linked author accounts, yet one accounted for 63% of commits attributed to user accounts.** For `object_store` the leading share was 31%. RemoteFS had one linked account for all 69 commits. The upstream `smb` had five, with one accounting for 23 of 29 commits. Each of those last two packages listed one individual owner on crates.io at collection. Keep the SMB client replaceable.

| Project | Distinct user accounts | Leading account / user commits | Bot commits | Unclassified | Crate owners |
| --- | ---: | ---: | ---: | ---: | ---: |
| OpenDAL | [118](https://api.github.com/repos/apache/opendal/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 970 / 1,533 (63%) | 68 | 0 | [6](https://crates.io/api/v1/crates/opendal/owners) |
| `object_store` | [20](https://api.github.com/repos/apache/arrow-rs-object-store/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 11 / 35 (31%) | 5 | 0 | [5](https://crates.io/api/v1/crates/object_store/owners) |
| RemoteFS | [1](https://api.github.com/repos/veeso/remotefs-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 69 / 69 (100%) | 0 | 0 | [1](https://crates.io/api/v1/crates/remotefs/owners) |
| Fusio | [0](https://api.github.com/repos/tonbo-io/fusio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | — | 0 | 0 | [2](https://crates.io/api/v1/crates/fusio/owners) |
| `vfs` | [0](https://api.github.com/repos/manuel-woelker/rust-vfs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | — | 0 | 0 | [1](https://crates.io/api/v1/crates/vfs/owners) |
| `smb` | [5](https://api.github.com/repos/afiffon/smb-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 23 / 29 (79%) | 0 | 0 | [1](https://crates.io/api/v1/crates/smb/owners) |
| `smb-rs` | [2](https://api.github.com/repos/JayTsu-sh/smb-rs/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 10 / 17 (59%) | 0 | 25 | [1](https://crates.io/api/v1/crates/smb-rs/owners) |
| Compio | [20](https://api.github.com/repos/compio-rs/compio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 36 / 104 (35%) | 33 | 0 | [1](https://crates.io/api/v1/crates/compio/owners) |
| Tokio | [91](https://api.github.com/repos/tokio-rs/tokio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z) | 98 / 272 (36%) | 0 | 0 | [2 + 1 team](https://crates.io/api/v1/crates/tokio/owners) |

The author links open the first page of commits. I checked every page. GitHub marks 25 commits in the `smb-rs` fork with no linked user or bot, so its split covers just 17 of 42 commits. A fork can include inherited history. A listed owner can publish or represent a team. These figures cannot establish who reviews code, responds to incidents or will maintain a project in the future.

## Ecosystem and adoption

The package links expose release history and download totals. Each dependency count links to the crates.io reverse-dependency query. Optional and development dependencies are included. A declaration is evidence of integration, even if it targets an older version or ships behind a feature.

| Package | Stable version | Downloads, 90d | Direct reverse dependencies | 2026 stable releases |
| --- | ---: | ---: | ---: | ---: |
| [OpenDAL](https://crates.io/api/v1/crates/opendal) | 0.60.0 | 7,689,403 | [209](https://crates.io/api/v1/crates/opendal/reverse_dependencies?page=1&per_page=1) | 11 |
| [object_store](https://crates.io/api/v1/crates/object_store) | 0.14.3 | 40,360,481 | [813](https://crates.io/api/v1/crates/object_store/reverse_dependencies?page=1&per_page=1) | 7 |
| [RemoteFS](https://crates.io/api/v1/crates/remotefs) | 1.2.1 | 8,884 | [16](https://crates.io/api/v1/crates/remotefs/reverse_dependencies?page=1&per_page=1) | 4 |
| [remotefs-smb](https://crates.io/api/v1/crates/remotefs-smb) | 1.2.1 | 3,838 | [4](https://crates.io/api/v1/crates/remotefs-smb/reverse_dependencies?page=1&per_page=1) | 7 |
| [Fusio](https://crates.io/api/v1/crates/fusio) | 0.6.1 | 3,899 | [7](https://crates.io/api/v1/crates/fusio/reverse_dependencies?page=1&per_page=1) | 2 |
| [vfs](https://crates.io/api/v1/crates/vfs) | 0.13.0 | 1,589,130 | [60](https://crates.io/api/v1/crates/vfs/reverse_dependencies?page=1&per_page=1) | 1 |
| [smb](https://crates.io/api/v1/crates/smb) | 0.13.0 | 60,405 | [4](https://crates.io/api/v1/crates/smb/reverse_dependencies?page=1&per_page=1) | 5 |
| [smb-rs](https://crates.io/api/v1/crates/smb-rs) | 0.14.0 | 78 | [0](https://crates.io/api/v1/crates/smb-rs/reverse_dependencies?page=1&per_page=1) | 1 |
| [Compio](https://crates.io/api/v1/crates/compio) | 0.19.2 | 510,832 | [191](https://crates.io/api/v1/crates/compio/reverse_dependencies?page=1&per_page=1) | 4 |
| [Tokio](https://crates.io/api/v1/crates/tokio) | 1.55.1 | 413,432,798 | [94,688](https://crates.io/api/v1/crates/tokio/reverse_dependencies?page=1&per_page=1) | 30 |

OpenDAL also [lists Apache Iceberg Rust, Databend and RisingWave as users](https://docs.rs/crate/opendal/0.60.0/source/users.md). [DataFusion](https://crates.io/api/v1/crates/datafusion/56.1.0/dependencies) depends on `object_store`. [Lance](https://crates.io/api/v1/crates/lance-io/15.0.0/dependencies) and [sccache](https://crates.io/api/v1/crates/sccache/0.23.0/dependencies) offer OpenDAL integrations. [Termscp](https://crates.io/api/v1/crates/termscp/1.2.3/dependencies) uses RemoteFS and makes SMB optional. All four published reverse dependencies of [`smb`](https://crates.io/api/v1/crates/smb/reverse_dependencies?page=1&per_page=30) referenced lines older than 0.13 at collection. Plan to qualify that release ourselves.

### Adapter health can differ from the parent project

| Adapter | Stable version | Downloads, 90d | Reverse dependencies | Source commits, 90d | Relevant dependency |
| --- | ---: | ---: | ---: | ---: | --- |
| [opendal-service-fs](https://crates.io/api/v1/crates/opendal-service-fs) | 0.60.0 | 1,952,002 | [5](https://crates.io/api/v1/crates/opendal-service-fs/reverse_dependencies?page=1&per_page=1) | [38](https://api.github.com/repos/apache/opendal/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=core%2Fservices%2Ffs%2Fsrc) | opendal-core 0.60.0 |
| [opendal-service-compfs](https://crates.io/api/v1/crates/opendal-service-compfs) | 0.60.0 | 445 | [1](https://crates.io/api/v1/crates/opendal-service-compfs/reverse_dependencies?page=1&per_page=1) | [20](https://api.github.com/repos/apache/opendal/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=core%2Fservices%2Fcompfs%2Fsrc) | compio 0.19.1, opendal-core 0.60.0 |
| [opendal-service-s3](https://crates.io/api/v1/crates/opendal-service-s3) | 0.60.0 | 3,667,038 | [5](https://crates.io/api/v1/crates/opendal-service-s3/reverse_dependencies?page=1&per_page=1) | [73](https://api.github.com/repos/apache/opendal/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=core%2Fservices%2Fs3%2Fsrc) | opendal-core 0.60.0 |
| [object_store_opendal](https://crates.io/api/v1/crates/object_store_opendal) | 0.61.0 | 2,140,041 | [8](https://crates.io/api/v1/crates/object_store_opendal/reverse_dependencies?page=1&per_page=1) | [39](https://api.github.com/repos/apache/opendal/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=integrations%2Fobject_store%2Fsrc) | object_store 0.14.2, opendal 0.60.0 |
| [compio-fs](https://crates.io/api/v1/crates/compio-fs) | 0.12.2 | 384,593 | [9](https://crates.io/api/v1/crates/compio-fs/reverse_dependencies?page=1&per_page=1) | [3](https://api.github.com/repos/compio-rs/compio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=compio-fs%2Fsrc) | compio-io 0.10.1 |
| [fusio-opendal](https://crates.io/api/v1/crates/fusio-opendal) | 0.6.0 | 14 | [0](https://crates.io/api/v1/crates/fusio-opendal/reverse_dependencies?page=1&per_page=1) | [0](https://api.github.com/repos/tonbo-io/fusio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=fusio-opendal%2Fsrc) | opendal 0.50.1 |
| [fusio-object-store](https://crates.io/api/v1/crates/fusio-object-store) | 0.6.0 | 53 | [1](https://crates.io/api/v1/crates/fusio-object-store/reverse_dependencies?page=1&per_page=1) | [0](https://api.github.com/repos/tonbo-io/fusio/commits?per_page=100&since=2026-10-02T00:00:00Z&until=2026-12-30T16:00:00Z&path=fusio-object-store%2Fsrc) | object_store 0.12 |

**Compfs has seen recent work despite its low adoption.** Twenty commits touched its source directory, compared with 38 for Fs and 73 for S3. Both local adapters saw changes on December 24, after the published 0.60.0 release. The runtime comparison also needs care. One commit touched the Compio facade, three touched `compio-fs` and 137 landed across the repository.

The only direct reverse dependency recorded for `opendal-service-compfs` was the [OpenDAL facade](https://crates.io/api/v1/crates/opendal-service-compfs/reverse_dependencies?page=1&per_page=1). Projects selecting a facade feature can use the service indirectly. Even so, the download difference between Compfs and Fs argues for a separate reliability test.

The [Apache bridge manifest](https://docs.rs/crate/object_store_opendal/0.61.0/source/Cargo.toml#80) allows the current 0.14.x and 0.60.x lines. The published [Fusio OpenDAL](https://docs.rs/crate/fusio-opendal/0.6.0/source/Cargo.toml) and [Fusio object store](https://docs.rs/crate/fusio-object-store/0.6.0/source/Cargo.toml) bridges constrain their dependencies to older lines. Adopting them together with the current Apache releases could bring in two incompatible versions of the same API.

**Build requirements.** The [OpenDAL](https://docs.rs/crate/opendal/0.60.0/source/Cargo.toml) and [object_store](https://docs.rs/crate/object_store/0.14.3/source/Cargo.toml) releases declare Rust 1.95. [RemoteFS](https://docs.rs/crate/remotefs/1.2.1/source/Cargo.toml) declares 1.98.0, and the two [SMB](https://docs.rs/crate/smb/0.13.0/source/Cargo.toml) [clients](https://docs.rs/crate/smb-rs/0.14.0/source/Cargo.toml) declare 1.93. Enable only the providers needed for a proposed test. A declared minimum does not guarantee a build with every combination of optional dependencies.

### SSH transport for SFTP

SFTP runs over SSH. [Rustls](https://docs.rs/rustls/0.23.49/rustls/) implements
TLS. Changing an HTTP client's TLS settings cannot select the SSH provider.
WebDAV and S3 use Reqwest with native TLS. Reqwest also brings in the
standalone [rustls-pki-types](https://docs.rs/rustls-pki-types/1.16.0/)
package for certificate and key types. This build has no `rustls` TLS engine.
The [OpenDAL 0.60.0 service](https://docs.rs/crate/opendal-service-sftp/0.60.0/source/Cargo.toml#70)
enables the default features of [russh 0.65.4](https://docs.rs/crate/russh/0.65.4/source/Cargo.toml#39).
Cargo combines features, so requesting `ring` elsewhere still leaves
[AWS-LC selected](https://docs.rs/crate/russh/0.65.4/source/src/cipher/mod.rs#26).
The [ring 0.17.14 build](https://docs.rs/crate/ring/0.17.14/source/build.rs#340)
would also use packaged [NASM objects on Windows x64](https://docs.rs/crate/ring/0.17.14/source/build.rs#435).
An archive checksum covers these objects but cannot establish how they were built.

The [workspace patch](../Cargo.toml) resolves `russh` directly to a
[local copy of the published library](../vendor/russh/README.md).
Its version is `0.65.4+rustcrypto`. OpenDAL 0.60.0 requires the 0.65
series. The local change uses [ssh-cipher](https://docs.rs/ssh-cipher/0.3.0/ssh_cipher/)
for OpenSSH ChaCha20-Poly1305 and [aes-gcm](https://docs.rs/aes-gcm/0.11.1/aes_gcm/)
for the GCM ciphers. OpenDAL still drives host verification, login and
the SFTP pool. The editor starts no SSH subprocess.

**Maintenance trade-off.** The previous build re-exported
[`nordisk-russh` 0.65.5](https://crates.io/crates/nordisk-russh/0.65.5).
On 31 December 2026 UTC, crates.io reported one release each of
[the fork](https://crates.io/api/v1/crates/nordisk-russh)
and [its utilities](https://crates.io/api/v1/crates/nordisk-russh-util),
both on 4 December. Recent download counts were 445 and 437.
[Upstream russh](https://crates.io/api/v1/crates/russh) had 7,828,817
recent downloads and released 0.67.1 on 22 December. Neither fork package
remains in the lockfile. Clip Review now owns the provider patch and
must track [upstream advisories](https://github.com/RustSec/advisory-db/tree/main/crates/russh)
and fixes, including fixes released outside the 0.65 line. Reassess the
patch when OpenDAL or upstream SSH exposes a suitable provider.

**Source checks.** All 59 upstream Rust sources and the original
manifest matched the [0.65.4 release revision](https://github.com/Eugeny/russh/tree/4977b1afba8802137ac93f3e2c8bf916c35f437c/russh).
The [import notes](../vendor/russh/README.md) record the release digest.
The provider changes five existing source files and the local manifest.
A sixth file supplies test fixtures. Run `git diff 51681b9 -- vendor/russh`
to review the change. The Windows build ID covers this manifest and
source tree because Cargo records no checksum for path packages.

The upstream [russh-util 0.52.0](https://crates.io/crates/russh-util/0.52.0)
archive had SHA-256
`668424a5dde0bcb45b55ba7de8476b93831b4aa2fa6947e145f3b053e22c60b6`.
Its publication metadata marks the repository dirty. All three source
files matched the [recorded revision](https://github.com/Eugeny/russh/tree/3d09c20c52a542ffa327723d3a44cb1edd9b0ca4/russh-util).
The original manifest changed only the version from 0.51.0 to 0.52.0.
Both archive hashes also matched the workspace lockfile from before
the fork. The utility's Chrono dependency applies to WebAssembly.

On Windows, all 591 registry archives in the resolved workspace matched
the lockfile. The isolated SFTP tree contained 206 packages. Shared
features brought the [workspace inspection](../tools/check-sftp) to
212 packages and 8,432 files. A separate comparison checked all 211
registry archives in that graph. All 8,158 extracted files matched
their archive entries byte for byte. The remaining files were 211
Cargo extraction markers and 63 local package files. No checked binary
extensions or common executable and object signatures were found.
These checks cover SFTP. The editor still uses the Windows SDK and FFmpeg.
Repeat the [Windows inspection](windows.md#inspect-the-sftp-build)
and [storage tests](windows.md#repeat-the-checks) after upgrades.

The [RustSec database snapshot](https://github.com/RustSec/advisory-db/tree/3231c6234257742c4c9db43aa07cf9eaad7f9279/crates)
contained 67 advisories for names in that graph. One was withdrawn and
two versions of `hashbrown` needed a check against the same advisory.
All 67 active version comparisons matched a patched or unaffected range.
This included checking the upstream base 0.65.4 against all seven
[russh advisories](https://github.com/RustSec/advisory-db/tree/3231c6234257742c4c9db43aa07cf9eaad7f9279/crates/russh).
These checks give no independent security audit of the local changes.

The [host verification test](../crates/storage/tests/host_keys.rs)
counts password requests. An unknown key, a key for another port, a
changed key and a revoked key each produced zero requests. A trusted
server received one login attempt and rejected the disposable password.
The test left every temporary known-hosts file unchanged.

On Linux the [protocol tests](../crates/storage/tests/protocol.rs) also
passed against a separate AsyncSSH 2.23.0 server on loopback. The server
offered one cipher at a time. Each pairing below passed concurrent reads
and refused to follow a file replaced by a link outside the grant.

| Host key | Negotiated cipher |
| --- | --- |
| Ed25519 | `chacha20-poly1305@openssh.com` |
| ECDSA P-256 | `aes256-gcm@openssh.com` |
| Ed25519 | `aes256-ctr` |

Each test used a 1 MiB rekey threshold. A separate low-level client
read the generated file twice with each of these ciphers and with
`aes128-gcm@openssh.com` explicitly enabled. The [upstream defaults](../vendor/russh/src/negotiation.rs)
omit AES-128-GCM, so a server offering only that cipher cannot be
opened through OpenDAL. The [packet tests](../crates/storage/tests/transport.rs)
compare both packet directions against six generated AsyncSSH fixtures
and reject damaged headers, payloads, tags and truncated packets.

## Implications for Clip Review

### Keep the existing Windows grant

Clip Review stores a [folder ID, relative path and content identity](../crates/core/src/model.rs#L155).
[MediaRoot](../crates/media/src/sources/root.rs) resolves the name against
an explicitly granted [filesystem](../crates/storage/src/lib.rs).
On Windows, [Stamp](../crates/storage/src/stamp.rs) checks the final path
and file metadata on one handle. The [FFmpeg bridge](../crates/media/src/windows/reader.cpp)
reads through the [validated reader](../crates/media/src/reader.rs). Opening
a name again requires another identity check. A folder generation, a live
file version and a portable content identity have separate roles. The
[architecture](architecture.md#read-only-filesystems-for-originals) describes
how an edit stays portable across providers and reconnects.

**Do not construct a local storage adapter against a missing original without a specific no-write guarantee.** Both OpenDAL [Fs](https://docs.rs/crate/opendal-service-fs/0.60.0/source/src/backend.rs#101) and [Compfs](https://docs.rs/crate/opendal-service-compfs/0.60.0/source/src/backend.rs#64) can create the configured directory when it is missing. OpenDAL's [confined join](https://docs.rs/crate/opendal-core/0.60.0/source/src/raw/path.rs#148) checks the path lexically. The [`object_store` local backend](https://docs.rs/crate/object_store/0.14.3/source/src/local.rs#227) follows symlinks. Keep the final handle and directory checks inside the editor's grant boundary, including for junctions.

### Where async changes the design

| Option | What the released code does | Effect on our choice |
| --- | --- | --- |
| [Compio file I/O](https://docs.rs/crate/compio-fs/0.12.2/source/src/file.rs#201) | Issues offset reads from a shared reference. Its [Windows opener](https://docs.rs/crate/compio-fs/0.12.2/source/src/open_options/windows.rs#81) uses an overlapped handle and offloads open to a blocking worker. | First experiment for concurrent reads. Separately bound opens and metadata calls. |
| [Tokio filesystem](https://docs.rs/tokio/1.55.1/tokio/fs/) | Offloads ordinary Windows file work. Dropping the future can leave a blocking operation running. | Keep a bounded worker baseline. Measure outstanding work after a seek. |
| [OpenDAL Fs](https://docs.rs/crate/opendal-service-fs/0.60.0/source/src/reader.rs#120) and [Compfs](https://docs.rs/crate/opendal-service-compfs/0.60.0/source/src/reader.rs#78) | Fs dispatches blocking reads. Compfs already calls Compio's `read_at` through a dispatcher. | Test the existing integration before writing another. Isolate it to disposable folders until it meets the grant contract. |
| [Fusio's Tokio reader](https://docs.rs/crate/fusio/0.6.1/source/src/impls/disk/tokio/mod.rs#118) | On Windows, `read_exact_at` takes `&mut self` and performs seek followed by read. | Concurrent cursors need separate handles or synchronization. This weakens the case for the abstraction here. |
| [`object_store`](https://docs.rs/crate/object_store/0.14.3/source/src/lib.rs#1154) | Supports multiple ranges, listing and [conditional reads](https://docs.rs/crate/object_store/0.14.3/source/src/lib.rs#1727). | Strong fit for versioned objects and range reads when an object service is required. |

The [preview worker](../crates/app/src/preview.rs) already invalidates obsolete requests. A blocked read can still occupy its worker after the playhead moves. Let the UI and headless agent share a bounded scheduler. Prioritize audio deadlines, the requested picture and upcoming cuts over thumbnail scans. FFmpeg's synchronous AVIO callback can wait on the decoder worker. Neither GPUI nor the audio device thread should wait on the share. Keep persistent caching off by default and [preview proxies opt-in](review.md#prepare-a-local-preview-of-a-slow-clip-or-shot).

### When a direct SMB client is warranted

For an existing Windows login, keep the UNC path through the OS. Choose `smb-rs://` to manage a share session independently of the OS. Qualify credentials, permissions, disconnects and server compatibility separately.

- **`smb` 0.13.0** offers [async positioned reads](https://docs.rs/crate/smb/0.13.0/source/src/resource/file_util.rs#34) and its [project](https://docs.rs/crate/smb/0.13.0) documents SMB2/3, NTLM and Kerberos. The community is small. It has the longer release history of the two direct clients.
- **`smb-rs` 0.14.0** is a [separate fork](https://docs.rs/crate/smb-rs/0.14.0) with [per-operation deadlines and cancellation](https://docs.rs/crate/smb-rs/0.14.0/source/src/domain/operation.rs#108). Both packages expose the Rust import `smb`. Pin the Cargo package name. The fork had 78 downloads and no reverse dependencies at collection.
- **`remotefs-smb` 1.2.1** removed the async Rust client documented for earlier releases. Check the [released client list](https://docs.rs/crate/remotefs-smb/1.2.1/source/src/lib.rs#11) and [change record](https://docs.rs/crate/remotefs-smb/1.2.1/source/CHANGELOG.md#25). Its Windows WNet and Unix Pavao clients are blocking. An async wrapper cannot by itself promise cancellation of in-flight network I/O.

## What would justify changing the reader?

1. **Test correctness before speed.** Open a Unicode folder with video, images, a PNG sequence and a LUT. Replace a file while the reader is warm. Disconnect, reconnect the wrong same-name file, then reconnect the verified original. Reject escapes and stale replies. A missing directory must stay missing. Preserve working bytes and the editing token on reconnect.
2. **Compare the same workload.** Use the [existing Windows run](plan.md#windows-playback-and-handoff) as the control. It submitted 3,840 of 3,840 preview slots in each 64-second local and loopback run, with a worst observed 57.78 ms gap. Repeat with an independent NAS, concurrent audio and thumbnails, rapid seeks and injected latency. Record median and p95 seek-to-picture time, worst gaps, cut misses, outstanding reads, bytes fetched, peak RAM and disk writes. Compare actual decoded frames.
3. **Keep a reason to switch.** Advance only if seek latency or stalls improve without new missed cuts, stale frames, uncontrolled memory growth or background copies. An export must fail cleanly when the original goes offline even if a proxy is cached. A retry to the same output should succeed after verified recovery.

## Evidence and counting rules

- **Snapshot.** The 90 calendar dates run from 2 October 2026 at 00:00 UTC through 30 December at 16:00 UTC. The final date is partial. GitHub activity uses that cutoff. Registry downloads, stars and dependency totals are live values sampled shortly afterwards. Future queries will move.
- **Maintenance.** Count non-yanked, non-prerelease versions by publication time. Take the highest such version as the release under review, including 0.x. Count [default-branch commits](https://docs.github.com/en/rest/commits/commits#list-commits) from one-item pages and [merged pull requests](https://docs.github.com/en/search-github/searching-on-github/searching-issues-and-pull-requests) using the same time limits. The counts cover the full repository, including documentation and automation.
- **Package activity.** Filter the same commit query by the released crate’s `src` path. Read the package location from `.cargo_vcs_info.json` or check the [object_store source root](https://api.github.com/repos/apache/arrow-rs-object-store/contents/src/lib.rs). Check path results against the branch commit IDs. One commit can touch several packages. Changes inside `src` can include tests, comments and mechanical updates. A later commit may be absent from the published release.
- **Contributors.** For each repository, walk the same default-branch query with 100 results per page. Check unique commit IDs against the total. Count distinct GitHub author IDs of type `User` and separate `Bot` and unclassified commits. A user account can run automation. The leading share uses only user-attributed commits. Read user and team counts from the package’s crates.io owners endpoint. The [package sheet](storage-ecosystem/packages.csv) includes the queries and aggregate counts.
- **Adoption.** Use the registry's [`recent_downloads` field](https://github.com/rust-lang/crates.io/blob/main/crates/crates_io_api_types/src/lib.rs) for the rolling 90 days and `meta.total` on its reverse-dependency endpoint. Downloads include CI and repeat fetches. Reverse dependencies span versions. Repository stars, forks, license strings and declared Rust versions are in the [package sheet](storage-ecosystem/packages.csv). A blank Rust version means the package did not declare one.
- **Coverage.** Verify the archive hashes against crates.io and the service hashes against [OpenDAL's shipped lockfile](https://docs.rs/crate/opendal/0.60.0/source/Cargo.lock). Match features to registration calls and unique implementation crates. Exclude the Azure common helper, transports, layers and wrappers. Inspect declarations before simulation layers, cross-check missing readers and listers, then trace the range path. The [inventory](storage-ecosystem/opendal-services.csv) gives source links for every row. Named S3 profiles inherit family-level declarations. Endpoint behavior, optional features and OS support still require tests.

### Repeat the counts in Windows PowerShell

Run the following from the repository root. Both tables use the saved
snapshot and work offline. The third row narrows the list to **69 names
in 39 families** with all three folder operations and a range or position
passed into the reader. It includes the S3 family under its different
service names. The editor's enabled services are listed in the
[storage manifest](../crates/storage/Cargo.toml).

```powershell
$catalogue = Import-Csv -LiteralPath .\docs\storage-ecosystem\opendal-services.csv
$folders = $catalogue | Where-Object {
    $_.stat -eq 'yes' -and $_.list -eq 'yes' -and $_.read -eq 'yes'
}
$range = $folders | Where-Object {
    $_.reader_path -in 'positioned reader', 'range or offset passed to reader'
}
$sets = [ordered]@{
    Catalogue = $catalogue
    Folders = $folders
    'Range candidates' = $range
}
$sets.GetEnumerator() | ForEach-Object {
    [pscustomobject]@{
        Coverage = $_.Key
        Names = $_.Value.Count
        Families = @($_.Value | Group-Object implementation_package).Count
    }
} | Format-Table -AutoSize
Import-Csv -LiteralPath .\docs\storage-ecosystem\packages.csv |
    Where-Object { $_.package -in 'opendal', 'object_store', 'smb', 'smb-rs' } |
    Format-Table package, stable_version, repo_commits_90d, reverse_dependencies -AutoSize
```
