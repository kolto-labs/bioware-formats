# Changelog

## [0.3.0](https://github.com/kolto-labs/bioware-formats/compare/kotor-ncs-v0.2.0...kotor-ncs-v0.3.0) (2026-12-22)


### Features

* **ncs:** expose decompiler IR and index recursive call graphs ([#51](https://github.com/kolto-labs/bioware-formats/issues/51)) ([eab522b](https://github.com/kolto-labs/bioware-formats/commit/eab522b37ee1ea3fddae3b6b335ee908f92b0fab))

## [0.2.0](https://github.com/kolto-labs/kotor-formats/compare/kotor-ncs-v0.1.0...kotor-ncs-v0.2.0) (2026-12-16)


### Bug Fixes

* **ci:** restore workspace checks on main ([#6](https://github.com/kolto-labs/kotor-formats/issues/6)) ([c3a0a91](https://github.com/kolto-labs/kotor-formats/commit/c3a0a91048911a431b68aa475e7e95870081f01d))
* **kotor-ncs:** keep initialisers when a sub's result feeds an expression ([3952cba](https://github.com/kolto-labs/kotor-formats/commit/3952cba4840d61c673c8853ab74df7ac7d8becd5))
* **release:** restore MIT and synchronize the workspace lockfile ([#8](https://github.com/kolto-labs/kotor-formats/issues/8)) ([aec4505](https://github.com/kolto-labs/kotor-formats/commit/aec4505e327993d27f08e9a5bf1888811e84b9e0))

## Changelog

## Unreleased

### Features

* NCS bytecode reader and writer, plus a DeNCS-algorithm decompiler to NSS.
* The decompiler takes its engine-function signatures from a caller-supplied `ActionTable` (`ActionTable::from_nwscript` parses an install's `nwscript.nss`). No engine-function data is compiled in.
