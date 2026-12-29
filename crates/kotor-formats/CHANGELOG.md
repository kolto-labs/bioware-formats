# Changelog

## [0.5.0](https://github.com/kolto-labs/bioware-formats/compare/v0.4.0...v0.5.0) (2026-12-29)


### Features

* add opt-in source-preserving GFF and Infinity 2DA writes ([#44](https://github.com/kolto-labs/bioware-formats/issues/44)) ([11be59d](https://github.com/kolto-labs/bioware-formats/commit/11be59dc5152fd3001cf158c70dfe1ff6b15f8ac))
* **aurora:** read and write native BioWare DDS ([#46](https://github.com/kolto-labs/bioware-formats/issues/46)) ([6b1a6e8](https://github.com/kolto-labs/bioware-formats/commit/6b1a6e81c401e1f901498fed22e3874828aa1a8a))
* **aurora:** share JRL quest definitions with Odyssey ([#42](https://github.com/kolto-labs/bioware-formats/issues/42)) ([cdf4346](https://github.com/kolto-labs/bioware-formats/commit/cdf4346310cbc55fd34b7e8ecbaffa84b73727ae))
* **dds:** preserve DX10 BC1 and BC3 surfaces ([9fd202e](https://github.com/kolto-labs/bioware-formats/commit/9fd202e9f2dfdab21ef9713fe7cfd6a13e3daa42))
* **eclipse:** edit nested GFF4 scalars without repacking ([#57](https://github.com/kolto-labs/bioware-formats/issues/57)) ([d244ba1](https://github.com/kolto-labs/bioware-formats/commit/d244ba1a10d750d8725c6f310d9b995af6405587))
* **erf:** preserve raw build stamps in ordered reconstruction ([c730550](https://github.com/kolto-labs/bioware-formats/commit/c730550ec97c7ccd9765a4490d594ceb8f183c27))
* **erf:** reconstruct ordered archive directories ([a599817](https://github.com/kolto-labs/bioware-formats/commit/a5998174c65a7899e4b352f40e42c0b1057c1424))
* **formats:** encode static PC Odyssey MDL and MDX geometry ([#19](https://github.com/kolto-labs/bioware-formats/issues/19)) ([d94c7c2](https://github.com/kolto-labs/bioware-formats/commit/d94c7c21e33a55dc6d276a5acddd436892c88e05))
* **infinity:** inspect KEY V1 and rename resource references ([#35](https://github.com/kolto-labs/bioware-formats/issues/35)) ([655ddee](https://github.com/kolto-labs/bioware-formats/commit/655ddee40f7cc35c5c7af1636a437d225176431b))
* **infinity:** resolve and edit BIFF V1 payloads ([#59](https://github.com/kolto-labs/bioware-formats/issues/59)) ([2fbcefa](https://github.com/kolto-labs/bioware-formats/commit/2fbcefa1a89f72b113fb3eccdb2fcad93e0c8ebd))
* **mdl:** encode Odyssey reference nodes ([8a84749](https://github.com/kolto-labs/bioware-formats/commit/8a8474900a15e5fa7daddf281a1cb1e56da38370))
* **mdl:** encode PC Odyssey Lightsaber blade nodes ([c7a40ac](https://github.com/kolto-labs/bioware-formats/commit/c7a40ac9ff8d82435229aaf69214464ad789fd83))
* **ncs:** expose decompiler IR and index recursive call graphs ([#51](https://github.com/kolto-labs/bioware-formats/issues/51)) ([eab522b](https://github.com/kolto-labs/bioware-formats/commit/eab522b37ee1ea3fddae3b6b335ee908f92b0fab))
* **odyssey:** animate multiple named meshes in a tile ([#64](https://github.com/kolto-labs/bioware-formats/issues/64)) ([4348e00](https://github.com/kolto-labs/bioware-formats/commit/4348e00be2d266d2518ce52b18dffc1c52c2d769))
* **odyssey:** author Odyssey path graphs ([#23](https://github.com/kolto-labs/bioware-formats/issues/23)) ([c6ac77c](https://github.com/kolto-labs/bioware-formats/commit/c6ac77c3f04514c3bd570c7ca3fd8fceef3340f7))
* **odyssey:** bind PC models to named supermodels ([#76](https://github.com/kolto-labs/bioware-formats/issues/76)) ([e5f28f0](https://github.com/kolto-labs/bioware-formats/commit/e5f28f0e66bcfc44c1ac084da858368f4111c741))
* **odyssey:** decode BC1 and BC3 TPC mip pixels ([#43](https://github.com/kolto-labs/bioware-formats/issues/43)) ([7db4f71](https://github.com/kolto-labs/bioware-formats/commit/7db4f7147e38efb1a756febb1c24e1c254ee13a9))
* **odyssey:** edit controller values in the original MDL layout ([5fff72a](https://github.com/kolto-labs/bioware-formats/commit/5fff72a0f5f066d22fca0a36b70103e23e00b993))
* **odyssey:** edit mesh header colors and transparency hints ([61f86a7](https://github.com/kolto-labs/bioware-formats/commit/61f86a7e08f4d41f95b520e13af078ea5723b6d8))
* **odyssey:** edit model and mesh bounds ([e05cc1a](https://github.com/kolto-labs/bioware-formats/commit/e05cc1a13fd0175717802d4c506719ef74cd96fa))
* **odyssey:** edit PC model headers in place ([df76bee](https://github.com/kolto-labs/bioware-formats/commit/df76bee17f0619063de5532cdba02d8f75bc8cb0))
* **odyssey:** encode animation tracks for PC tile models ([#50](https://github.com/kolto-labs/bioware-formats/issues/50)) ([5ce884b](https://github.com/kolto-labs/bioware-formats/commit/5ce884bdfd8d2b7aa3084bd8dd95ca87c6cbe00a))
* **odyssey:** encode Bezier position and scale animation keys ([c927775](https://github.com/kolto-labs/bioware-formats/commit/c92777584106f6f91715731478fcaf768b0283c3))
* **odyssey:** encode door and placeable collision walkmeshes ([#49](https://github.com/kolto-labs/bioware-formats/issues/49)) ([1a8ce23](https://github.com/kolto-labs/bioware-formats/commit/1a8ce23fd68f51f720f9a052bb9052fc3d311d12))
* **odyssey:** encode nested tile animation tracks ([#66](https://github.com/kolto-labs/bioware-formats/issues/66)) ([851f15c](https://github.com/kolto-labs/bioware-formats/commit/851f15c8ac27b4b65943b1848328df74bf5b779d))
* **odyssey:** encode Odyssey area walkmeshes ([#12](https://github.com/kolto-labs/bioware-formats/issues/12)) ([7f6b7d5](https://github.com/kolto-labs/bioware-formats/commit/7f6b7d58923b2aae606d1864782c3e667911a8c2))
* **odyssey:** encode PC skin meshes and inverse bind poses ([#82](https://github.com/kolto-labs/bioware-formats/issues/82)) ([b1cd3ef](https://github.com/kolto-labs/bioware-formats/commit/b1cd3efa88232d0ce26d5583a27e43f3e0722fdf))
* **odyssey:** encode static tile dummy hierarchies ([#65](https://github.com/kolto-labs/bioware-formats/issues/65)) ([a93ed0d](https://github.com/kolto-labs/bioware-formats/commit/a93ed0d81802df193a92d1d9d62b753f04cc4f06))
* **odyssey:** encode static tile lights ([#62](https://github.com/kolto-labs/bioware-formats/issues/62)) ([d303001](https://github.com/kolto-labs/bioware-formats/commit/d30300193e48d37a558c3bfef94d108b54becf2f))
* **odyssey:** encode static tile particle emitters ([#63](https://github.com/kolto-labs/bioware-formats/issues/63)) ([051160c](https://github.com/kolto-labs/bioware-formats/commit/051160cea4691718fd4c222fdbef0e5cde3ed86c))
* **odyssey:** encode tile AABB collision nodes ([#61](https://github.com/kolto-labs/bioware-formats/issues/61)) ([8911148](https://github.com/kolto-labs/bioware-formats/commit/891114832482641b4aa7eee086b6b2a80b32a661))
* **odyssey:** encode tiles with multiple mesh nodes ([#60](https://github.com/kolto-labs/bioware-formats/issues/60)) ([9e2850b](https://github.com/kolto-labs/bioware-formats/commit/9e2850bf99ea63cef73f9759ca8e85c6ad1b0ea6))
* **odyssey:** expose native flipbook frame mip count ([#84](https://github.com/kolto-labs/bioware-formats/issues/84)) ([bea9886](https://github.com/kolto-labs/bioware-formats/commit/bea9886e9c76f546f9fd297725f5a6a1ad2c0f0d))
* **odyssey:** expose tile model fog and animation scale ([c2e3931](https://github.com/kolto-labs/bioware-formats/commit/c2e39315805cdb668bfb827d1474a4f1bd4ac8f1))
* **odyssey:** inspect and edit native save party tables ([#39](https://github.com/kolto-labs/bioware-formats/issues/39)) ([e65333b](https://github.com/kolto-labs/bioware-formats/commit/e65333b89fbce3e80e6b814e0189afa34555f795))
* **odyssey:** inspect and edit saved inventory item state ([#40](https://github.com/kolto-labs/bioware-formats/issues/40)) ([d23736d](https://github.com/kolto-labs/bioware-formats/commit/d23736dd1a61adf35681b0ca1dff5d98d92fecff))
* **odyssey:** preserve distinct render mesh orientation controllers ([95280be](https://github.com/kolto-labs/bioware-formats/commit/95280bec8b64509cddb4cca1c4a4e4a30f0d465d))
* **odyssey:** preserve donor-verified degenerate render faces ([026eaa7](https://github.com/kolto-labs/bioware-formats/commit/026eaa766de737c04d160f05a018ecce188ef880))
* **odyssey:** preserve inverted mesh sequence counters ([7094721](https://github.com/kolto-labs/bioware-formats/commit/7094721a700386ac0b05a349e31ba1e8c6972dd7))
* **odyssey:** preserve LYT source through position edits ([#73](https://github.com/kolto-labs/bioware-formats/issues/73)) ([64ee71c](https://github.com/kolto-labs/bioware-formats/commit/64ee71c099d149ebec3943a92771510dc50dc0fa))
* **odyssey:** preserve MDL model classifications ([#74](https://github.com/kolto-labs/bioware-formats/issues/74)) ([76452a1](https://github.com/kolto-labs/bioware-formats/commit/76452a16619fcedc5f44873ff7e58f9559ed361f))
* **odyssey:** preserve named light header orientations ([#113](https://github.com/kolto-labs/bioware-formats/issues/113)) ([81428bf](https://github.com/kolto-labs/bioware-formats/commit/81428bfaade6e38a8a959629f5c44d6d9261500b))
* **odyssey:** preserve named mesh centroids and surface areas ([81047ff](https://github.com/kolto-labs/bioware-formats/commit/81047ffe8527254a14961c4f0e1c58ad0b651da8))
* **odyssey:** preserve native TPC cubemaps ([#77](https://github.com/kolto-labs/bioware-formats/issues/77)) ([ca6e677](https://github.com/kolto-labs/bioware-formats/commit/ca6e6773ca58353c30f9c9b1580fe6ff9f98c2e3))
* **odyssey:** preserve original MDL controller metadata ([549f57d](https://github.com/kolto-labs/bioware-formats/commit/549f57d58a739f1736f5e3b991dd92b3d420171f))
* **odyssey:** preserve source MDL node numbering ([889e557](https://github.com/kolto-labs/bioware-formats/commit/889e557e137dc72a033d638e9076ebc5cac11cee))
* **odyssey:** preserve source MDX block placement ([a6e96db](https://github.com/kolto-labs/bioware-formats/commit/a6e96db34e93aff028c2c291e877699b99668ddf))
* **odyssey:** preserve source mesh face planes and neighbors ([56cdd56](https://github.com/kolto-labs/bioware-formats/commit/56cdd56bbfdbf5681eba2585ba1e8020c98e080e))
* **odyssey:** preserve source sibling order in models and clips ([ad657c2](https://github.com/kolto-labs/bioware-formats/commit/ad657c2b3018106eb50b717d7e0066d8c1727cf5))
* **odyssey:** preserve source-only empty render meshes ([6c7c7ef](https://github.com/kolto-labs/bioware-formats/commit/6c7c7efbb0703724f5653a5b5f1fc043ae2b7d94))
* **odyssey:** preserve static light orientation and controller order ([4eddb3b](https://github.com/kolto-labs/bioware-formats/commit/4eddb3bbe906d98d0ae93fcd81a1c418942418ef))
* **odyssey:** preserve static light rest positions ([2a2b6a6](https://github.com/kolto-labs/bioware-formats/commit/2a2b6a65a453452f5695d8e64669e825396519de))
* **odyssey:** preserve stored AABB mesh UVs ([55faf0d](https://github.com/kolto-labs/bioware-formats/commit/55faf0dd32e350dcd018e628eb070bdf51fea2b2))
* **odyssey:** preserve the AABB mesh render flag ([2707c26](https://github.com/kolto-labs/bioware-formats/commit/2707c26aca190492b5fa50f1317e1a129db44e70))
* **odyssey:** read and edit save global variable tables ([#37](https://github.com/kolto-labs/bioware-formats/issues/37)) ([cc12bc8](https://github.com/kolto-labs/bioware-formats/commit/cc12bc88042c82af347ddc5b095e712aabbdecfc))
* **odyssey:** read and rename save metadata ([ba38711](https://github.com/kolto-labs/bioware-formats/commit/ba387118238e67b3834ed54b80c2bfdddbd80475))
* **odyssey:** read and write BC1 and BC3 DDS textures ([#45](https://github.com/kolto-labs/bioware-formats/issues/45)) ([ac0b0cf](https://github.com/kolto-labs/bioware-formats/commit/ac0b0cffa65905a67bd4096ccf5afb32c12cd297))
* **odyssey:** read noncanonical retail layouts and visibility ([#70](https://github.com/kolto-labs/bioware-formats/issues/70)) ([1c06f4a](https://github.com/kolto-labs/bioware-formats/commit/1c06f4a41978f8aa75c43ee31deaf6bb24f79a89))
* **odyssey:** replace existing model material references ([ead2a2c](https://github.com/kolto-labs/bioware-formats/commit/ead2a2c1459865ae9365ebec2b723e6bd454d543))
* **odyssey:** round-trip compressed TPC flipbooks ([#78](https://github.com/kolto-labs/bioware-formats/issues/78)) ([8ca7c24](https://github.com/kolto-labs/bioware-formats/commit/8ca7c2490efd85d4e4afd6c33be0d0bf1df0d6bf))
* **odyssey:** set per-mesh PC MDL UV animation ([#85](https://github.com/kolto-labs/bioware-formats/issues/85)) ([13e037b](https://github.com/kolto-labs/bioware-formats/commit/13e037b57e7ab5037bb71c388ccc1f5b2e6fba7e))
* **odyssey:** translate baked area walkmesh coordinates ([#48](https://github.com/kolto-labs/bioware-formats/issues/48)) ([c0139db](https://github.com/kolto-labs/bioware-formats/commit/c0139dbbd4998b9295ae3e8e79af5b2c810a6c24))
* **odyssey:** write Bézier mesh material keys ([#69](https://github.com/kolto-labs/bioware-formats/issues/69)) ([6163d73](https://github.com/kolto-labs/bioware-formats/commit/6163d73daca36b934b52b7e9a3314763c333c67f))
* **odyssey:** write exact capsule resource names ([#52](https://github.com/kolto-labs/bioware-formats/issues/52)) ([eb386f9](https://github.com/kolto-labs/bioware-formats/commit/eb386f94e57d85c9461d381fee3cc7de350add7d))
* **odyssey:** write light animation tracks ([#71](https://github.com/kolto-labs/bioware-formats/issues/71)) ([16106d6](https://github.com/kolto-labs/bioware-formats/commit/16106d6fb6b8616a724ce2b8e1c7391cbeeb09fe))
* **odyssey:** write mesh animation material keys ([#68](https://github.com/kolto-labs/bioware-formats/issues/68)) ([35e7fe7](https://github.com/kolto-labs/bioware-formats/commit/35e7fe7d08b74652d0211ab7f243ccb6238c0c7e))
* **odyssey:** write packed MDL orientation keys ([#67](https://github.com/kolto-labs/bioware-formats/issues/67)) ([615edf9](https://github.com/kolto-labs/bioware-formats/commit/615edf904ee0f78c4c567ff17da1b463dbd12568))
* **odyssey:** write particle emitter animation tracks ([#72](https://github.com/kolto-labs/bioware-formats/issues/72)) ([a90916b](https://github.com/kolto-labs/bioware-formats/commit/a90916bf144217dd77c0f62b0bc204cc43eb4b83))
* **odyssey:** write PC dangly mesh deformation data ([#79](https://github.com/kolto-labs/bioware-formats/issues/79)) ([dd3d199](https://github.com/kolto-labs/bioware-formats/commit/dd3d1996ac70b213105fc8ebc6bf9939058f266c))
* **odyssey:** write static AABB mesh controllers ([98cb454](https://github.com/kolto-labs/bioware-formats/commit/98cb454ca5ac1bd0f4526fc39993f1def35e969f))
* **odyssey:** write static mesh alpha and self-illumination ([#91](https://github.com/kolto-labs/bioware-formats/issues/91)) ([fee76e9](https://github.com/kolto-labs/bioware-formats/commit/fee76e9f8faa3cb41b64255c385cc4027b35aca6))
* **textures:** encode shared native BC1 and BC3 blocks ([#83](https://github.com/kolto-labs/bioware-formats/issues/83)) ([3733084](https://github.com/kolto-labs/bioware-formats/commit/373308455bc98f00a33a5a23421d22ed98ce83ce))


### Bug Fixes

* **erf:** preserve Latin-1 names in ordered reconstruction ([72a5e10](https://github.com/kolto-labs/bioware-formats/commit/72a5e109cadd448fb9d8732f0e62a275bd49e45b))
* **infinity:** preserve surplus cells in stock 2DA rows ([#41](https://github.com/kolto-labs/bioware-formats/issues/41)) ([a9c9a10](https://github.com/kolto-labs/bioware-formats/commit/a9c9a10112e814e18c998b0f4be4b7f7f9636515))
* **odyssey:** accept empty retail LYT other sections ([#104](https://github.com/kolto-labs/bioware-formats/issues/104)) ([f7af382](https://github.com/kolto-labs/bioware-formats/commit/f7af382ddb90f5887efd6a3ffb242e8a4a404221))
* **odyssey:** accept rounded tile collision leaves ([a341779](https://github.com/kolto-labs/bioware-formats/commit/a3417794314b0f245e674f25c0a7971b0066e1c4))
* **odyssey:** edit materials in models with supermodels ([#75](https://github.com/kolto-labs/bioware-formats/issues/75)) ([adb6a58](https://github.com/kolto-labs/bioware-formats/commit/adb6a586fef6fb77d711af3a4a00fd262f3aa3d0))
* **odyssey:** enforce the PC dangly vertex count limit ([#81](https://github.com/kolto-labs/bioware-formats/issues/81)) ([9f91a65](https://github.com/kolto-labs/bioware-formats/commit/9f91a65ee5192474418e5f02866eeafb2b445768))
* **odyssey:** read legacy TPC frame rates on request ([#80](https://github.com/kolto-labs/bioware-formats/issues/80)) ([b7a42b5](https://github.com/kolto-labs/bioware-formats/commit/b7a42b524f7577047720cf3e684b578055459c90))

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
