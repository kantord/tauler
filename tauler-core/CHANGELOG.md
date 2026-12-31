# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.4.4](https://github.com/kantord/tauler/compare/tauler-core-v0.4.3...tauler-core-v0.4.4) - 2026-12-31

### Added

- add tauler-type-check, which finds mistakes in a layout without running it ([#1075](https://github.com/kantord/tauler/pull/1075))
- warn when a handler builds an event but does not return it ([#1071](https://github.com/kantord/tauler/pull/1071))
- add TypeScript definitions for layout files ([#1070](https://github.com/kantord/tauler/pull/1070))

### Fixed

- *(deps)* update patch updates ([#1079](https://github.com/kantord/tauler/pull/1079))
- ship the license files in every published crate and check licenses in CI ([#1078](https://github.com/kantord/tauler/pull/1078))
- *(deps)* update optative + quickjs ([#1076](https://github.com/kantord/tauler/pull/1076))
- close small gaps between the browser preview and the desktop ([#1072](https://github.com/kantord/tauler/pull/1072))
- make clicks, drags and redraws in the browser preview work like the desktop ([#1065](https://github.com/kantord/tauler/pull/1065))
- stop handlers and layout runs that never finish ([#1069](https://github.com/kantord/tauler/pull/1069))

## [0.4.3](https://github.com/kantord/tauler/compare/tauler-core-v0.4.2...tauler-core-v0.4.3) - 2026-12-28

### Fixed

- *(deps)* update oxc crates to v0.164.0 ([#1024](https://github.com/kantord/tauler/pull/1024))
- report layout errors at their line in layout.op.mdx ([#1018](https://github.com/kantord/tauler/pull/1018))
- *(deps)* update rust crate wasm-bindgen to v0.2.131 ([#1006](https://github.com/kantord/tauler/pull/1006))
- *(deps)* update patch updates ([#985](https://github.com/kantord/tauler/pull/985))

### Other

- more style&structural&accuracy improvements ([#1011](https://github.com/kantord/tauler/pull/1011))

## [0.4.2](https://github.com/kantord/tauler/compare/tauler-core-v0.4.1...tauler-core-v0.4.2) - 2026-12-20

### Fixed

- *(deps)* update oxc crates to v0.163.0 ([#972](https://github.com/kantord/tauler/pull/972))
- *(deps)* update oxc crates to v0.162.0 ([#968](https://github.com/kantord/tauler/pull/968))

### Other

- documentation improvements ([#976](https://github.com/kantord/tauler/pull/976))

## [0.4.1](https://github.com/kantord/tauler/compare/tauler-core-v0.4.0...tauler-core-v0.4.1) - 2026-12-09

### Fixed

- *(deps)* bump serde to 1.0.230 ([#953](https://github.com/kantord/tauler/pull/953))
- *(deps)* update optative + quickjs ([#917](https://github.com/kantord/tauler/pull/917))
- *(deps)* update oxc crates to v0.161.0 ([#937](https://github.com/kantord/tauler/pull/937))

### Other

- update serde-json ([#945](https://github.com/kantord/tauler/pull/945))
- *(deps)* update patch updates ([#921](https://github.com/kantord/tauler/pull/921))

## [0.4.0](https://github.com/kantord/tauler/compare/tauler-core-v0.3.15...tauler-core-v0.4.0) - 2026-12-01

### Added

- add useDispatch and useService, alias useEvents and Module ([#865](https://github.com/kantord/tauler/pull/865))
- support component-scoped state ([#854](https://github.com/kantord/tauler/pull/854))

### Fixed

- *(deps)* replace yanked sha2 0.11.2 ([#922](https://github.com/kantord/tauler/pull/922))
- *(deps)* update patch updates ([#907](https://github.com/kantord/tauler/pull/907))
- *(deps)* update oxc crates to v0.160.0 ([#896](https://github.com/kantord/tauler/pull/896))
- *(deps)* update oxc crates to v0.159.0 ([#852](https://github.com/kantord/tauler/pull/852))
- *(deps)* update oxc crates to v0.158.0 ([#844](https://github.com/kantord/tauler/pull/844))

### Other

- *(deps)* update rust crate rstest to v0.29.0 ([#891](https://github.com/kantord/tauler/pull/891))
- remove dead code, lint all targets, check unused deps in CI ([#853](https://github.com/kantord/tauler/pull/853))

## [0.3.15](https://github.com/kantord/tauler/compare/tauler-core-v0.3.14...tauler-core-v0.3.15) - 2026-11-18

### Added

- allow keeping arbitrary state between ticks ([#838](https://github.com/kantord/tauler/pull/838))

## [0.3.14](https://github.com/kantord/tauler/compare/tauler-core-v0.3.13...tauler-core-v0.3.14) - 2026-11-15

### Other

- updated the following local packages: tauler-ui-macro

## [0.3.13](https://github.com/kantord/tauler/compare/tauler-core-v0.3.12...tauler-core-v0.3.13) - 2026-11-07

### Fixed

- *(deps)* update rust crate wasm-bindgen to v0.2.130 ([#747](https://github.com/kantord/tauler/pull/747))

## [0.3.12](https://github.com/kantord/tauler/compare/tauler-core-v0.3.11...tauler-core-v0.3.12) - 2026-11-05

### Added

- add measureText for exact text widths in layouts and figures ([#723](https://github.com/kantord/tauler/pull/723))
- resolve import "d3" in pages; keep prop data intact ([#722](https://github.com/kantord/tauler/pull/722))

## [0.3.11](https://github.com/kantord/tauler/compare/tauler-core-v0.3.10...tauler-core-v0.3.11) - 2026-10-29

### Added

- accept any JSON value as a D3Figure key ([#716](https://github.com/kantord/tauler/pull/716))

## [0.3.10](https://github.com/kantord/tauler/compare/tauler-core-v0.3.9...tauler-core-v0.3.10) - 2026-10-29

### Fixed

- *(deps)* update takumi crates ([#712](https://github.com/kantord/tauler/pull/712))
- redraw d3 figures when only their size changes ([#711](https://github.com/kantord/tauler/pull/711))

## [0.3.9](https://github.com/kantord/tauler/compare/tauler-core-v0.3.8...tauler-core-v0.3.9) - 2026-10-25

### Added

- add native d3 support ([#675](https://github.com/kantord/tauler/pull/675))

## [0.3.8](https://github.com/kantord/tauler/compare/tauler-core-v0.3.7...tauler-core-v0.3.8) - 2026-10-21

### Added

- add themeColor(token, alpha) global for theme colours as values ([#650](https://github.com/kantord/tauler/pull/650))

### Other

- *(deps)* update rust crate rstest to v0.28.0 ([#653](https://github.com/kantord/tauler/pull/653))

## [0.3.7](https://github.com/kantord/tauler/compare/tauler-core-v0.3.6...tauler-core-v0.3.7) - 2026-10-15

### Added

- add some built-in themes ([#628](https://github.com/kantord/tauler/pull/628))

### Fixed

- *(deps)* update patch updates ([#630](https://github.com/kantord/tauler/pull/630))
- *(deps)* update patch updates ([#616](https://github.com/kantord/tauler/pull/616))

## [0.3.6](https://github.com/kantord/tauler/compare/tauler-core-v0.3.5...tauler-core-v0.3.6) - 2026-10-03

### Fixed

- *(deps)* update optative + quickjs ([#596](https://github.com/kantord/tauler/pull/596))
- *(deps)* pin dependencies ([#592](https://github.com/kantord/tauler/pull/592))

## [0.3.5](https://github.com/kantord/tauler/compare/tauler-core-v0.3.4...tauler-core-v0.3.5) - 2026-10-03

### Fixed

- *(deps)* update patch updates ([#593](https://github.com/kantord/tauler/pull/593))

## [0.3.4](https://github.com/kantord/tauler/compare/tauler-core-v0.3.3...tauler-core-v0.3.4) - 2026-09-19

### Added

- add HOME const ([#573](https://github.com/kantord/tauler/pull/573))

## [0.3.3](https://github.com/kantord/tauler/compare/tauler-core-v0.3.2...tauler-core-v0.3.3) - 2026-09-14

### Added

- allow reconciling config files from tauler ([#546](https://github.com/kantord/tauler/pull/546))

### Fixed

- *(deps)* update optative + quickjs ([#559](https://github.com/kantord/tauler/pull/559))

### Other

- batch of small fixes ([#544](https://github.com/kantord/tauler/pull/544))
- *(deps)* update rust crate rstest to 0.27.0 ([#542](https://github.com/kantord/tauler/pull/542))

## [0.3.2](https://github.com/kantord/tauler/compare/tauler-core-v0.3.1...tauler-core-v0.3.2) - 2026-09-08

### Fixed

- *(deps)* update patch updates ([#532](https://github.com/kantord/tauler/pull/532))
- correct output DPR, primary-output, and gap-overflow bugs ([#529](https://github.com/kantord/tauler/pull/529))

## [0.3.1](https://github.com/kantord/tauler/compare/tauler-core-v0.3.0...tauler-core-v0.3.1) - 2026-09-06

### Added

- add <Workspaces /> wrapper ([#523](https://github.com/kantord/tauler/pull/523))

## [0.3.0](https://github.com/kantord/tauler/compare/tauler-core-v0.2.5...tauler-core-v0.3.0) - 2026-09-03

### Fixed

- hide ScrollArea's scrollbar thumb when nothing needs scrolling ([#501](https://github.com/kantord/tauler/pull/501))

## [0.2.5](https://github.com/kantord/tauler/compare/tauler-core-v0.2.4...tauler-core-v0.2.5) - 2026-08-30

### Added

- add scroll area component ([#499](https://github.com/kantord/tauler/pull/499))

## [0.2.2](https://github.com/kantord/tauler/compare/tauler-core-v0.2.1...tauler-core-v0.2.2) - 2026-08-28

### Other

- updated the following local packages: tauler-ui-macro

## [0.2.1](https://github.com/kantord/tauler/compare/tauler-core-v0.2.0...tauler-core-v0.2.1) - 2026-08-26

### Fixed

- *(deps)* update rust crate optative-script to v0.0.11 ([#476](https://github.com/kantord/tauler/pull/476))

## [0.2.0](https://github.com/kantord/tauler/compare/tauler-core-v0.1.10...tauler-core-v0.2.0) - 2026-08-23

### Added

- use "real" optative on landing page demo ([#468](https://github.com/kantord/tauler/pull/468))
- support custom font rules ([#463](https://github.com/kantord/tauler/pull/463))

## [0.1.9](https://github.com/kantord/tauler/compare/tauler-core-v0.1.8...tauler-core-v0.1.9) - 2026-08-22

### Added

- make it easy to make anything reconcilable ([#447](https://github.com/kantord/tauler/pull/447))

## [0.1.7](https://github.com/kantord/tauler/compare/tauler-core-v0.1.6...tauler-core-v0.1.7) - 2026-08-18

### Added

- add basic web support ([#415](https://github.com/kantord/tauler/pull/415))

### Fixed

- *(deps)* update patch updates ([#419](https://github.com/kantord/tauler/pull/419))
- *(deps)* pin dependencies ([#418](https://github.com/kantord/tauler/pull/418))
