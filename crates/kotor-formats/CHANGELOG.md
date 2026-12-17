# Changelog

## [0.5.0](https://github.com/kolto-labs/bioware-formats/compare/v0.4.0...v0.5.0) (2026-12-17)


### Features

* add opt-in source-preserving GFF and Infinity 2DA writes ([#44](https://github.com/kolto-labs/bioware-formats/issues/44)) ([11be59d](https://github.com/kolto-labs/bioware-formats/commit/11be59dc5152fd3001cf158c70dfe1ff6b15f8ac))
* **aurora:** read and write native BioWare DDS ([#46](https://github.com/kolto-labs/bioware-formats/issues/46)) ([6b1a6e8](https://github.com/kolto-labs/bioware-formats/commit/6b1a6e81c401e1f901498fed22e3874828aa1a8a))
* **aurora:** share JRL quest definitions with Odyssey ([#42](https://github.com/kolto-labs/bioware-formats/issues/42)) ([cdf4346](https://github.com/kolto-labs/bioware-formats/commit/cdf4346310cbc55fd34b7e8ecbaffa84b73727ae))
* **formats:** encode static PC Odyssey MDL and MDX geometry ([#19](https://github.com/kolto-labs/bioware-formats/issues/19)) ([d94c7c2](https://github.com/kolto-labs/bioware-formats/commit/d94c7c21e33a55dc6d276a5acddd436892c88e05))
* **infinity:** inspect KEY V1 and rename resource references ([#35](https://github.com/kolto-labs/bioware-formats/issues/35)) ([655ddee](https://github.com/kolto-labs/bioware-formats/commit/655ddee40f7cc35c5c7af1636a437d225176431b))
* **odyssey:** author Odyssey path graphs ([#23](https://github.com/kolto-labs/bioware-formats/issues/23)) ([c6ac77c](https://github.com/kolto-labs/bioware-formats/commit/c6ac77c3f04514c3bd570c7ca3fd8fceef3340f7))
* **odyssey:** decode BC1 and BC3 TPC mip pixels ([#43](https://github.com/kolto-labs/bioware-formats/issues/43)) ([7db4f71](https://github.com/kolto-labs/bioware-formats/commit/7db4f7147e38efb1a756febb1c24e1c254ee13a9))
* **odyssey:** encode animation tracks for PC tile models ([#50](https://github.com/kolto-labs/bioware-formats/issues/50)) ([5ce884b](https://github.com/kolto-labs/bioware-formats/commit/5ce884bdfd8d2b7aa3084bd8dd95ca87c6cbe00a))
* **odyssey:** encode door and placeable collision walkmeshes ([#49](https://github.com/kolto-labs/bioware-formats/issues/49)) ([1a8ce23](https://github.com/kolto-labs/bioware-formats/commit/1a8ce23fd68f51f720f9a052bb9052fc3d311d12))
* **odyssey:** encode Odyssey area walkmeshes ([#12](https://github.com/kolto-labs/bioware-formats/issues/12)) ([7f6b7d5](https://github.com/kolto-labs/bioware-formats/commit/7f6b7d58923b2aae606d1864782c3e667911a8c2))
* **odyssey:** inspect and edit native save party tables ([#39](https://github.com/kolto-labs/bioware-formats/issues/39)) ([e65333b](https://github.com/kolto-labs/bioware-formats/commit/e65333b89fbce3e80e6b814e0189afa34555f795))
* **odyssey:** inspect and edit saved inventory item state ([#40](https://github.com/kolto-labs/bioware-formats/issues/40)) ([d23736d](https://github.com/kolto-labs/bioware-formats/commit/d23736dd1a61adf35681b0ca1dff5d98d92fecff))
* **odyssey:** read and edit save global variable tables ([#37](https://github.com/kolto-labs/bioware-formats/issues/37)) ([cc12bc8](https://github.com/kolto-labs/bioware-formats/commit/cc12bc88042c82af347ddc5b095e712aabbdecfc))
* **odyssey:** read and write BC1 and BC3 DDS textures ([#45](https://github.com/kolto-labs/bioware-formats/issues/45)) ([ac0b0cf](https://github.com/kolto-labs/bioware-formats/commit/ac0b0cffa65905a67bd4096ccf5afb32c12cd297))
* **odyssey:** translate baked area walkmesh coordinates ([#48](https://github.com/kolto-labs/bioware-formats/issues/48)) ([c0139db](https://github.com/kolto-labs/bioware-formats/commit/c0139dbbd4998b9295ae3e8e79af5b2c810a6c24))
* **odyssey:** write exact capsule resource names ([#52](https://github.com/kolto-labs/bioware-formats/issues/52)) ([eb386f9](https://github.com/kolto-labs/bioware-formats/commit/eb386f94e57d85c9461d381fee3cc7de350add7d))


### Bug Fixes

* **infinity:** preserve surplus cells in stock 2DA rows ([#41](https://github.com/kolto-labs/bioware-formats/issues/41)) ([a9c9a10](https://github.com/kolto-labs/bioware-formats/commit/a9c9a10112e814e18c998b0f4be4b7f7f9636515))

## [0.4.0](https://github.com/kolto-labs/kotor-formats/compare/v0.3.0...v0.4.0) (2026-12-16)


### Features

* **eclipse:** inspect GFF V4.0 templates and edit inline scalars ([f3b3380](https://github.com/kolto-labs/kotor-formats/commit/f3b33801c5900e1b7cdd70e9bc361e88901e264b))
* **formats:** extract and replace Aurora and Odyssey audio payloads ([#24](https://github.com/kolto-labs/kotor-formats/issues/24)) ([7a3d321](https://github.com/kolto-labs/kotor-formats/commit/7a3d321605b0365b93fd35e781f7fc5e03598fee))
* **formats:** share Aurora archive codecs and support NWN EE KEY/BIF ([#34](https://github.com/kolto-labs/kotor-formats/issues/34)) ([a893a22](https://github.com/kolto-labs/kotor-formats/commit/a893a22eb9d2ca3f98be234331d0f6644dc20d5d))
* **infinity:** edit plaintext 2DA V1.0 tables ([#28](https://github.com/kolto-labs/kotor-formats/issues/28)) ([b400c4e](https://github.com/kolto-labs/kotor-formats/commit/b400c4efe7cf678b53a4358ec706995ae9492949))
* **odyssey:** add typed LYT and VIS text codecs ([393bc99](https://github.com/kolto-labs/kotor-formats/commit/393bc99f0edb8e1a5ce35f9370c7f8b9796cf8f5))
* **odyssey:** expose shared borrowed archive directories ([a44d6cf](https://github.com/kolto-labs/kotor-formats/commit/a44d6cf0bcbfb62e2f4c86ad01d872d8fd46f36a))
* **odyssey:** inspect and retarget dialogue links ([ad3cd1b](https://github.com/kolto-labs/kotor-formats/commit/ad3cd1be49a6fb64dfaa35e69cfd29b0c8aa62a9))
* **odyssey:** read and write LIP timing tracks ([ca2e374](https://github.com/kolto-labs/kotor-formats/commit/ca2e374ef0bfb6165398d645ab71fcdd937b45e3))
* **odyssey:** read and write single-layer TPC textures ([bf2ab20](https://github.com/kolto-labs/kotor-formats/commit/bf2ab2099984c78a796e18fcabf2c4bb243ad4b0))


### Bug Fixes

* **release:** keep the workspace tag marked latest ([#27](https://github.com/kolto-labs/kotor-formats/issues/27)) ([3f8762f](https://github.com/kolto-labs/kotor-formats/commit/3f8762f0ed2e317ea1e04b9e865c2fc0c5a61a4a))
* **release:** track changes across the formats workspace ([a45af68](https://github.com/kolto-labs/kotor-formats/commit/a45af688b35c478c5989ecfea11ab4501f01a344))

## [0.3.0](https://github.com/kolto-labs/kotor-formats/compare/v0.2.0...v0.3.0) (2026-12-16)


### Features

* **aurora:** edit TXI settings and font coordinates ([8dcbad4](https://github.com/kolto-labs/kotor-formats/commit/8dcbad4dd5643f4a4e08e7669e5c13b3d63dedf3))
* **aurora:** edit TXI settings and font coordinates ([37d8001](https://github.com/kolto-labs/kotor-formats/commit/37d800115a33922d0043de127741c00d6fa758ad))
* **aurora:** read and write NWN and KotOR LTR tables ([cfb5fc6](https://github.com/kolto-labs/kotor-formats/commit/cfb5fc6aa43e373b529fb353999959fc3eb21193))

## [0.2.0](https://github.com/kolto-labs/kotor-formats/compare/v0.1.0...v0.2.0) (2026-12-16)


### Features

* **formats:** write KEY/BIF archives and zero-row 2DA ([#5](https://github.com/kolto-labs/kotor-formats/issues/5)) ([44c95bf](https://github.com/kolto-labs/kotor-formats/commit/44c95bfe330d7c50aba7986d429f2a8dbe515ac5))


### Bug Fixes

* **ci:** restore workspace checks on main ([#6](https://github.com/kolto-labs/kotor-formats/issues/6)) ([c3a0a91](https://github.com/kolto-labs/kotor-formats/commit/c3a0a91048911a431b68aa475e7e95870081f01d))
* **release:** restore MIT and synchronize the workspace lockfile ([#8](https://github.com/kolto-labs/kotor-formats/issues/8)) ([aec4505](https://github.com/kolto-labs/kotor-formats/commit/aec4505e327993d27f08e9a5bf1888811e84b9e0))

## [0.3.0](https://github.com/kolto-labs/kotor-formats/compare/v0.2.1...v0.3.0) (2026-08-31)


### Features

* hold the instruction-file reader and writer here too ([#9](https://github.com/kolto-labs/kotor-formats/issues/9)) ([2fc4ea8](https://github.com/kolto-labs/kotor-formats/commit/2fc4ea8692d26bd275030156c367024c9f6aa9a9))


### Bug Fixes

* give each crate a literal version so release-please can bump it ([#2](https://github.com/kolto-labs/kotor-formats/issues/2)) ([6adb54a](https://github.com/kolto-labs/kotor-formats/commit/6adb54ae97736d8a39ac45e63a848b74cdef84e5))
* release the crates as one unit so a tag is usable ([#12](https://github.com/kolto-labs/kotor-formats/issues/12)) ([162a273](https://github.com/kolto-labs/kotor-formats/commit/162a273d417fd08cf65d426c288e3177fa586a1f))

## [0.2.0](https://github.com/kolto-labs/kotor-formats/compare/v0.1.1...v0.2.0) (2026-08-31)


### Features

* hold the instruction-file reader and writer here too ([#9](https://github.com/kolto-labs/kotor-formats/issues/9)) ([2fc4ea8](https://github.com/kolto-labs/kotor-formats/commit/2fc4ea8692d26bd275030156c367024c9f6aa9a9))

## [0.1.1](https://github.com/kolto-labs/kotor-formats/compare/v0.1.0...v0.1.1) (2026-08-31)


### Bug Fixes

* give each crate a literal version so release-please can bump it ([#2](https://github.com/kolto-labs/kotor-formats/issues/2)) ([6adb54a](https://github.com/kolto-labs/kotor-formats/commit/6adb54ae97736d8a39ac45e63a848b74cdef84e5))
