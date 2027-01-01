# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.13.6](https://github.com/kantord/tauler/compare/tauler-v0.13.5...tauler-v0.13.6) - 2027-01-01

### Other

- update Cargo.lock dependencies

## [0.13.5](https://github.com/kantord/tauler/compare/tauler-v0.13.4...tauler-v0.13.5) - 2027-01-01

### Added

- add tauler-type-check, which finds mistakes in a layout without running it ([#1075](https://github.com/kantord/tauler/pull/1075))
- warn when a handler builds an event but does not return it ([#1071](https://github.com/kantord/tauler/pull/1071))
- add TypeScript definitions for layout files ([#1070](https://github.com/kantord/tauler/pull/1070))

### Fixed

- ship license files and third-party notices in release downloads ([#1083](https://github.com/kantord/tauler/pull/1083))
- *(deps)* update patch updates ([#1079](https://github.com/kantord/tauler/pull/1079))
- ship the license files in every published crate and check licenses in CI ([#1078](https://github.com/kantord/tauler/pull/1078))
- *(deps)* update takumi crates ([#1080](https://github.com/kantord/tauler/pull/1080))
- *(deps)* update rust crate jsonschema to v0.68.0 ([#1077](https://github.com/kantord/tauler/pull/1077))
- *(deps)* update optative + quickjs ([#1076](https://github.com/kantord/tauler/pull/1076))
- *(deps)* update rust crate flate2 to v1.2.0 ([#1074](https://github.com/kantord/tauler/pull/1074))
- *(deps)* update patch updates ([#1073](https://github.com/kantord/tauler/pull/1073))
- make clicks, drags and redraws in the browser preview work like the desktop ([#1065](https://github.com/kantord/tauler/pull/1065))
- *(deps)* update patch updates ([#1067](https://github.com/kantord/tauler/pull/1067))
- stop handlers and layout runs that never finish ([#1069](https://github.com/kantord/tauler/pull/1069))
- leave a panel blank instead of crashing when it cannot be drawn ([#1061](https://github.com/kantord/tauler/pull/1061))
- stop everything subprocesses started when tauler is signalled twice ([#1060](https://github.com/kantord/tauler/pull/1060))

### Other

- wait for events instead of polling in the presenter, reconciler and outputs threads ([#1086](https://github.com/kantord/tauler/pull/1086))
- open popups over the wallpaper without drawing it again on X11 ([#1066](https://github.com/kantord/tauler/pull/1066))
- stop redrawing panels when only their click handlers change ([#1068](https://github.com/kantord/tauler/pull/1068))
- open popups over the wallpaper without drawing it again on Wayland and macOS ([#1064](https://github.com/kantord/tauler/pull/1064))
- decode a broken image file again only when it changes ([#1058](https://github.com/kantord/tauler/pull/1058))

## [0.13.4](https://github.com/kantord/tauler/compare/tauler-v0.13.2...tauler-v0.13.4) - 2026-12-30

### Fixed

- *(wayland)* report the pressed button in p.buttons ([#1055](https://github.com/kantord/tauler/pull/1055))
- *(deps)* update patch updates ([#1050](https://github.com/kantord/tauler/pull/1050))
- stop crashing on cut-off images embedded in a layout ([#1051](https://github.com/kantord/tauler/pull/1051))
- *(deps)* update takumi crates ([#1033](https://github.com/kantord/tauler/pull/1033))
- stop subprocesses when tauler crashes or is killed ([#1038](https://github.com/kantord/tauler/pull/1038))
- *(deps)* update rust crate ureq to v3.6.1 ([#1041](https://github.com/kantord/tauler/pull/1041))
- stop crashing on cut-off image files ([#1043](https://github.com/kantord/tauler/pull/1043))
- *(deps)* bump zbus to 5.19.2 and 6.10.0 for RUSTSEC-2026-0740 and RUSTSEC-2026-0741 ([#1045](https://github.com/kantord/tauler/pull/1045))
- *(deps)* update optative + quickjs ([#1039](https://github.com/kantord/tauler/pull/1039))
- stop repainting an unchanged wallpaper on every Wayland configure ([#1036](https://github.com/kantord/tauler/pull/1036))
- *(deps)* update patch updates ([#1037](https://github.com/kantord/tauler/pull/1037))
- *(deps)* update rust crate jsonschema to v0.67.0 ([#1025](https://github.com/kantord/tauler/pull/1025))
- *(deps)* update rust crate proc-macro2 to v1.0.109 ([#1027](https://github.com/kantord/tauler/pull/1027))
- *(deps)* update rust crate tokio to v1.55.0 ([#1026](https://github.com/kantord/tauler/pull/1026))
- *(deps)* update oxc crates to v0.164.0 ([#1024](https://github.com/kantord/tauler/pull/1024))
- stop subprocesses when tauler is ended by a signal ([#1022](https://github.com/kantord/tauler/pull/1022))
- log every handler error, not only the first per position ([#1021](https://github.com/kantord/tauler/pull/1021))
- log missing and undecodable image files ([#1020](https://github.com/kantord/tauler/pull/1020))
- update ctx when the screen or DPI changes ([#1019](https://github.com/kantord/tauler/pull/1019))
- report layout errors at their line in layout.op.mdx ([#1018](https://github.com/kantord/tauler/pull/1018))
- *(deps)* update rust crate wasm-bindgen to v0.2.131 ([#1006](https://github.com/kantord/tauler/pull/1006))
- *(tauler-i3)* write no gaps on Wayland ([#1015](https://github.com/kantord/tauler/pull/1015))
- *(deps)* bump zbus to 5.19.1 and 6.9.0 for RUSTSEC-2026-0724 ([#1012](https://github.com/kantord/tauler/pull/1012))
- *(deps)* update rust crate zbus to v6.8.0 ([#996](https://github.com/kantord/tauler/pull/996))
- *(deps)* update patch updates ([#985](https://github.com/kantord/tauler/pull/985))

### Other

- map system font files instead of reading them into memory ([#1048](https://github.com/kantord/tauler/pull/1048))
- share each repainted frame with the X11 panel instead of copying it ([#1047](https://github.com/kantord/tauler/pull/1047))
- limit the frame cache by size and make the limit configurable ([#1046](https://github.com/kantord/tauler/pull/1046))
- keep the wallpaper in memory only while a panel shows it ([#1042](https://github.com/kantord/tauler/pull/1042))
- *(deps)* update dependency rust to v1.101.0 ([#1010](https://github.com/kantord/tauler/pull/1010))
- draw frames without a second pixel buffer or per-tick context copies ([#1035](https://github.com/kantord/tauler/pull/1035))
- release ([#994](https://github.com/kantord/tauler/pull/994))
- keep wasm-bindgen-cli in step with the wasm-bindgen crate ([#1023](https://github.com/kantord/tauler/pull/1023))
- more style&structural&accuracy improvements ([#1011](https://github.com/kantord/tauler/pull/1011))
- *(docgen)* update knob and slider snapshots for takumi 2.23 ([#1009](https://github.com/kantord/tauler/pull/1009))
- *(web-e2e)* pass the resolvers argument resvg 0.51 requires ([#1008](https://github.com/kantord/tauler/pull/1008))

## [0.13.3](https://github.com/kantord/tauler/compare/tauler-v0.13.2...tauler-v0.13.3) - 2026-12-28

### Fixed

- *(deps)* update oxc crates to v0.164.0 ([#1024](https://github.com/kantord/tauler/pull/1024))
- stop subprocesses when tauler is ended by a signal ([#1022](https://github.com/kantord/tauler/pull/1022))
- log every handler error, not only the first per position ([#1021](https://github.com/kantord/tauler/pull/1021))
- log missing and undecodable image files ([#1020](https://github.com/kantord/tauler/pull/1020))
- update ctx when the screen or DPI changes ([#1019](https://github.com/kantord/tauler/pull/1019))
- report layout errors at their line in layout.op.mdx ([#1018](https://github.com/kantord/tauler/pull/1018))
- *(deps)* update rust crate wasm-bindgen to v0.2.131 ([#1006](https://github.com/kantord/tauler/pull/1006))
- *(tauler-i3)* write no gaps on Wayland ([#1015](https://github.com/kantord/tauler/pull/1015))
- *(deps)* bump zbus to 5.19.1 and 6.9.0 for RUSTSEC-2026-0724 ([#1012](https://github.com/kantord/tauler/pull/1012))
- *(deps)* update rust crate zbus to v6.8.0 ([#996](https://github.com/kantord/tauler/pull/996))
- *(deps)* update patch updates ([#985](https://github.com/kantord/tauler/pull/985))

### Other

- keep wasm-bindgen-cli in step with the wasm-bindgen crate ([#1023](https://github.com/kantord/tauler/pull/1023))
- more style&structural&accuracy improvements ([#1011](https://github.com/kantord/tauler/pull/1011))
- *(docgen)* update knob and slider snapshots for takumi 2.23 ([#1009](https://github.com/kantord/tauler/pull/1009))
- *(web-e2e)* pass the resolvers argument resvg 0.51 requires ([#1008](https://github.com/kantord/tauler/pull/1008))

## [0.13.2](https://github.com/kantord/tauler/compare/tauler-v0.13.1...tauler-v0.13.2) - 2026-12-20

### Fixed

- *(deps)* update rust crate jsonschema to v0.66.1 ([#969](https://github.com/kantord/tauler/pull/969))
- *(deps)* update oxc crates to v0.163.0 ([#972](https://github.com/kantord/tauler/pull/972))
- *(deps)* update patch updates ([#973](https://github.com/kantord/tauler/pull/973))
- *(deps)* update oxc crates to v0.162.0 ([#968](https://github.com/kantord/tauler/pull/968))
- *(deps)* update patch updates ([#963](https://github.com/kantord/tauler/pull/963))
- *(deps)* update rust crate accesskit_unix to v0.24.2 ([#955](https://github.com/kantord/tauler/pull/955))

## [0.13.1](https://github.com/kantord/tauler/compare/tauler-v0.13.0...tauler-v0.13.1) - 2026-12-09

### Fixed

- *(deps)* bump serde to 1.0.230 ([#953](https://github.com/kantord/tauler/pull/953))
- *(deps)* update optative + quickjs ([#917](https://github.com/kantord/tauler/pull/917))
- *(deps)* update rust crate zbus to v6.6.0 ([#944](https://github.com/kantord/tauler/pull/944))
- *(deps)* update rust crate ureq to v3.6.0 ([#942](https://github.com/kantord/tauler/pull/942))
- *(deps)* update rust crate jsonschema to v0.64.1 ([#938](https://github.com/kantord/tauler/pull/938))
- *(deps)* update oxc crates to v0.161.0 ([#937](https://github.com/kantord/tauler/pull/937))

### Other

- skip semver check until a release with unyanked serde is published ([#954](https://github.com/kantord/tauler/pull/954))
- update serde-json ([#945](https://github.com/kantord/tauler/pull/945))
- *(deps)* update dependency rust to v1.100.1 ([#915](https://github.com/kantord/tauler/pull/915))
- *(deps)* update patch updates ([#921](https://github.com/kantord/tauler/pull/921))

## [0.13.0](https://github.com/kantord/tauler/compare/tauler-v0.12.0...tauler-v0.13.0) - 2026-12-01

### Added

- add useDispatch and useService, alias useEvents and Module ([#865](https://github.com/kantord/tauler/pull/865))
- support component-scoped state ([#854](https://github.com/kantord/tauler/pull/854))

### Fixed

- *(deps)* replace yanked sha2 0.11.2 ([#922](https://github.com/kantord/tauler/pull/922))
- *(deps)* update rust crate cached to v4.2.0 ([#919](https://github.com/kantord/tauler/pull/919))
- *(deps)* update patch updates ([#910](https://github.com/kantord/tauler/pull/910))
- *(deps)* update patch updates ([#907](https://github.com/kantord/tauler/pull/907))
- *(deps)* update rust crate clap to v4.6.10 ([#902](https://github.com/kantord/tauler/pull/902))
- *(deps)* update rust crate jsonschema to v0.63.1 ([#892](https://github.com/kantord/tauler/pull/892))
- *(deps)* update oxc crates to v0.160.0 ([#896](https://github.com/kantord/tauler/pull/896))
- *(deps)* update patch updates ([#893](https://github.com/kantord/tauler/pull/893))
- *(deps)* update rust crate jsonschema to v0.62.0 ([#881](https://github.com/kantord/tauler/pull/881))
- *(deps)* update rust crate notify to v9 ([#883](https://github.com/kantord/tauler/pull/883))
- *(deps)* update takumi crates ([#871](https://github.com/kantord/tauler/pull/871))
- *(deps)* update rust crate zbus to v6.5.0 ([#876](https://github.com/kantord/tauler/pull/876))
- *(deps)* update takumi crates ([#874](https://github.com/kantord/tauler/pull/874))
- *(deps)* update rust crate clap to v4.6.9 ([#869](https://github.com/kantord/tauler/pull/869))
- *(deps)* update rust crate zbus to v6.4.0 ([#870](https://github.com/kantord/tauler/pull/870))
- *(deps)* bump url to 2.5.9 for RUSTSEC-2026-0592 ([#863](https://github.com/kantord/tauler/pull/863))

### Other

- *(deps)* update rust crate rstest to v0.29.0 ([#891](https://github.com/kantord/tauler/pull/891))
- avoid double-caching charts ([#875](https://github.com/kantord/tauler/pull/875))
- restructure the data docs around who holds the state ([#866](https://github.com/kantord/tauler/pull/866))
- *(bench)* count instructions and allocations per stage ([#864](https://github.com/kantord/tauler/pull/864))
- *(deps)* update rust crate regex to v1.13.2 ([#858](https://github.com/kantord/tauler/pull/858))
- say what a key means, once, for every place that takes one ([#857](https://github.com/kantord/tauler/pull/857))
- *(state)* make the test-only StateStore::len crate-private ([#856](https://github.com/kantord/tauler/pull/856))
- remove dead code, lint all targets, check unused deps in CI ([#853](https://github.com/kantord/tauler/pull/853))

## [0.12.0](https://github.com/kantord/tauler/compare/tauler-v0.11.3...tauler-v0.12.0) - 2026-11-18

### Added

- allow keeping arbitrary state between ticks ([#838](https://github.com/kantord/tauler/pull/838))

### Fixed

- A Surface never notices a window destroyed from outside ([#831](https://github.com/kantord/tauler/pull/831))
- D3Figure: repaint once per update, not twice ([#830](https://github.com/kantord/tauler/pull/830))

## [0.11.3](https://github.com/kantord/tauler/compare/tauler-v0.11.2...tauler-v0.11.3) - 2026-11-15

### Fixed

- *(deps)* update rust crate vnc-rs to v0.6.1 ([#822](https://github.com/kantord/tauler/pull/822))
- *(deps)* update rust crate ureq to v3.5.2 ([#817](https://github.com/kantord/tauler/pull/817))

## [0.11.2](https://github.com/kantord/tauler/compare/tauler-v0.11.1...tauler-v0.11.2) - 2026-11-12

### Fixed

- *(deps)* update rust crate jsonschema to v0.61.0 ([#799](https://github.com/kantord/tauler/pull/799))
- *(deps)* update takumi crates ([#797](https://github.com/kantord/tauler/pull/797))
- *(deps)* update rust crate notify to v8.2.2 ([#795](https://github.com/kantord/tauler/pull/795))

## [0.11.1](https://github.com/kantord/tauler/compare/tauler-v0.11.0...tauler-v0.11.1) - 2026-11-10

### Added

- *(screenshot)* render layout.op.mdx with frontmatter ([#788](https://github.com/kantord/tauler/pull/788))
- *(wayland)* route panels and wallpapers to the output they name ([#781](https://github.com/kantord/tauler/pull/781))

### Fixed

- *(deps)* update rust crate minijinja to v3.1.0 ([#792](https://github.com/kantord/tauler/pull/792))
- *(watch)* canonicalize watched paths so hot reload fires via symlink ([#789](https://github.com/kantord/tauler/pull/789))
- *(deps)* update patch updates ([#786](https://github.com/kantord/tauler/pull/786))

### Other

- small fixes ([#782](https://github.com/kantord/tauler/pull/782))

## [0.11.0](https://github.com/kantord/tauler/compare/tauler-v0.10.1...tauler-v0.11.0) - 2026-11-08

### Fixed

- drop wayland wallpaper surface when its node is deleted ([#779](https://github.com/kantord/tauler/pull/779))
- a bunch of small fixes for wayland ([#777](https://github.com/kantord/tauler/pull/777))
- remove dead outer_gap setting ([#774](https://github.com/kantord/tauler/pull/774))
- support wallpapers on wayland ([#773](https://github.com/kantord/tauler/pull/773))

### Other

- improve docs accuracy ([#771](https://github.com/kantord/tauler/pull/771))

## [0.10.1](https://github.com/kantord/tauler/compare/tauler-v0.10.0...tauler-v0.10.1) - 2026-11-06

### Fixed

- *(deps)* update patch updates ([#740](https://github.com/kantord/tauler/pull/740))

## [0.10.0](https://github.com/kantord/tauler/compare/tauler-v0.9.0...tauler-v0.10.0) - 2026-11-05

### Added

- add measureText for exact text widths in layouts and figures ([#723](https://github.com/kantord/tauler/pull/723))
- resolve import "d3" in pages; keep prop data intact ([#722](https://github.com/kantord/tauler/pull/722))

### Fixed

- *(deps)* update rust crate zbus to v6.2.1 ([#727](https://github.com/kantord/tauler/pull/727))
- *(deps)* update takumi crates ([#728](https://github.com/kantord/tauler/pull/728))
- *(deps)* update rust crate cached to v4.1.0 ([#732](https://github.com/kantord/tauler/pull/732))
- *(deps)* update patch updates ([#726](https://github.com/kantord/tauler/pull/726))

## [0.9.0](https://github.com/kantord/tauler/compare/tauler-v0.8.0...tauler-v0.9.0) - 2026-10-29

### Added

- accept any JSON value as a D3Figure key ([#716](https://github.com/kantord/tauler/pull/716))

### Fixed

- *(deps)* update rust crate minijinja to v3.0.4 ([#717](https://github.com/kantord/tauler/pull/717))
- *(deps)* update takumi crates ([#708](https://github.com/kantord/tauler/pull/708))
- draw figures against the inputs of the Tick that requested them ([#715](https://github.com/kantord/tauler/pull/715))

## [0.8.0](https://github.com/kantord/tauler/compare/tauler-v0.7.2...tauler-v0.8.0) - 2026-10-29

### Fixed

- *(deps)* update takumi crates ([#712](https://github.com/kantord/tauler/pull/712))
- redraw d3 figures when only their size changes ([#711](https://github.com/kantord/tauler/pull/711))
- *(deps)* update patch updates ([#709](https://github.com/kantord/tauler/pull/709))
- *(deps)* update rust crate notify to v8.2.1 ([#702](https://github.com/kantord/tauler/pull/702))

## [0.7.2](https://github.com/kantord/tauler/compare/tauler-v0.7.1...tauler-v0.7.2) - 2026-10-27

### Fixed

- small stability fixes ([#701](https://github.com/kantord/tauler/pull/701))
- remove and move X11 panels without waiting for a repaint ([#698](https://github.com/kantord/tauler/pull/698))

### Other

- fix docs-related failures ([#700](https://github.com/kantord/tauler/pull/700))

## [0.7.1](https://github.com/kantord/tauler/compare/tauler-v0.7.0...tauler-v0.7.1) - 2026-10-26

### Fixed

- *(deps)* update rust crate zbus to v6.1.0 ([#693](https://github.com/kantord/tauler/pull/693))
- *(deps)* update rust crate minijinja to v3.0.3 ([#690](https://github.com/kantord/tauler/pull/690))
- *(deps)* update rust crate ureq to v3.5.0 ([#687](https://github.com/kantord/tauler/pull/687))

## [0.7.0](https://github.com/kantord/tauler/compare/tauler-v0.6.5...tauler-v0.7.0) - 2026-10-25

### Added

- add native d3 support ([#675](https://github.com/kantord/tauler/pull/675))

### Fixed

- *(deps)* update rust crate jsonschema to v0.60.0 ([#674](https://github.com/kantord/tauler/pull/674))
- *(deps)* update rust crate tokio to v1.54.1 ([#672](https://github.com/kantord/tauler/pull/672))
- *(deps)* update patch updates ([#673](https://github.com/kantord/tauler/pull/673))

## [0.6.5](https://github.com/kantord/tauler/compare/tauler-v0.6.4...tauler-v0.6.5) - 2026-10-23

### Added

- add pkgdir support ([#666](https://github.com/kantord/tauler/pull/666))

### Fixed

- *(deps)* update rust crate zbus to v6 ([#668](https://github.com/kantord/tauler/pull/668))
- *(deps)* update takumi crates ([#665](https://github.com/kantord/tauler/pull/665))

## [0.6.4](https://github.com/kantord/tauler/compare/tauler-v0.6.3...tauler-v0.6.4) - 2026-10-22

### Fixed

- *(deps)* update takumi crates ([#632](https://github.com/kantord/tauler/pull/632))
- paint <Workspaces> frame above its root-bg backdrop ([#661](https://github.com/kantord/tauler/pull/661))

### Other

- re-enable cargo-semver-checks in release-plz ([#657](https://github.com/kantord/tauler/pull/657))

### Fixed

- `<Workspaces>` frames are visible again. From the takumi bump in [#634](https://github.com/kantord/tauler/pull/634) until this fix, the generated frame panel's `tauler:root-bg` backdrop painted over the wrapper, so no card, border or shadow showed. Workaround on affected versions: add `relative` to the outer element of the `<Workspaces>` wrapper.

## [0.6.3](https://github.com/kantord/tauler/compare/tauler-v0.6.2...tauler-v0.6.3) - 2026-10-21

### Added

- add themeColor(token, alpha) global for theme colours as values ([#650](https://github.com/kantord/tauler/pull/650))

### Fixed

- *(deps)* update patch updates ([#644](https://github.com/kantord/tauler/pull/644))
- *(deps)* bump rustls-webpki and webpki-roots for RUSTSEC-2026-0381/0382 ([#654](https://github.com/kantord/tauler/pull/654))
- *(deps)* update rust crate jsonschema to v0.59.0 ([#648](https://github.com/kantord/tauler/pull/648))
- update a few dependencies ([#642](https://github.com/kantord/tauler/pull/642))

### Other

- skip semver check until 0.6.3 is tagged ([#655](https://github.com/kantord/tauler/pull/655))
- *(deps)* update rust crate rstest to v0.28.0 ([#653](https://github.com/kantord/tauler/pull/653))

## [0.6.2](https://github.com/kantord/tauler/compare/tauler-v0.6.1...tauler-v0.6.2) - 2026-10-15

### Added

- add some built-in themes ([#628](https://github.com/kantord/tauler/pull/628))

### Fixed

- *(deps)* update takumi crates ([#634](https://github.com/kantord/tauler/pull/634))
- *(deps)* update patch updates ([#630](https://github.com/kantord/tauler/pull/630))
- *(deps)* update patch updates ([#616](https://github.com/kantord/tauler/pull/616))

## [0.6.1](https://github.com/kantord/tauler/compare/tauler-v0.6.0...tauler-v0.6.1) - 2026-10-03

### Fixed

- *(deps)* update optative + quickjs ([#596](https://github.com/kantord/tauler/pull/596))
- *(deps)* pin dependencies ([#592](https://github.com/kantord/tauler/pull/592))

## [0.6.0](https://github.com/kantord/tauler/compare/tauler-v0.5.2...tauler-v0.6.0) - 2026-10-03

### Added

- add taulerbox crate ([#584](https://github.com/kantord/tauler/pull/584))
- add an opt-in latency trace from pointer event to PutImage ([#585](https://github.com/kantord/tauler/pull/585))

### Fixed

- *(deps)* update rust crate vnc-rs to 0.6.0 ([#598](https://github.com/kantord/tauler/pull/598))
- *(deps)* update patch updates ([#593](https://github.com/kantord/tauler/pull/593))
- *(deps)* update patch updates ([#590](https://github.com/kantord/tauler/pull/590))

### Other

- *(deps)* lock file maintenance ([#601](https://github.com/kantord/tauler/pull/601))
- *(deps)* lock file maintenance ([#594](https://github.com/kantord/tauler/pull/594))
- *(deps)* lock file maintenance ([#591](https://github.com/kantord/tauler/pull/591))

## [0.5.2](https://github.com/kantord/tauler/compare/tauler-v0.5.1...tauler-v0.5.2) - 2026-09-19

### Added

- add HOME const ([#573](https://github.com/kantord/tauler/pull/573))

### Fixed

- *(deps)* update rust crate takumi to v2.14.0 ([#578](https://github.com/kantord/tauler/pull/578))
- *(deps)* update patch updates ([#576](https://github.com/kantord/tauler/pull/576))

## [0.5.1](https://github.com/kantord/tauler/compare/tauler-v0.5.0...tauler-v0.5.1) - 2026-09-15

### Fixed

- specify js exception on stderr ([#571](https://github.com/kantord/tauler/pull/571))

## [0.5.0](https://github.com/kantord/tauler/compare/tauler-v0.4.1...tauler-v0.5.0) - 2026-09-14

### Added

- add package system ([#567](https://github.com/kantord/tauler/pull/567))

### Other

- *(deps)* bump rustls to 0.23.45 (RUSTSEC-2026-0285)

## [0.4.1](https://github.com/kantord/tauler/compare/tauler-v0.4.0...tauler-v0.4.1) - 2026-09-14

### Added

- allow reconciling config files from tauler ([#546](https://github.com/kantord/tauler/pull/546))

### Fixed

- *(test)* stop watching a path under the system temp dir on macOS ([#561](https://github.com/kantord/tauler/pull/561))
- *(deps)* update optative + quickjs ([#559](https://github.com/kantord/tauler/pull/559))

### Other

- *(deps)* lock file maintenance ([#565](https://github.com/kantord/tauler/pull/565))

## [0.4.0](https://github.com/kantord/tauler/compare/tauler-v0.3.2...tauler-v0.4.0) - 2026-09-09

### Fixed

- support per-display dpr ([#541](https://github.com/kantord/tauler/pull/541))
- resync panel position when RandR output geometry changes ([#540](https://github.com/kantord/tauler/pull/540))
- *(deps)* update rust crate takumi to v2.13.7 ([#539](https://github.com/kantord/tauler/pull/539))

### Other

- batch of small fixes ([#544](https://github.com/kantord/tauler/pull/544))
- *(deps)* lock file maintenance ([#502](https://github.com/kantord/tauler/pull/502))
- *(deps)* update rust crate rstest to 0.27.0 ([#542](https://github.com/kantord/tauler/pull/542))

## [0.3.2](https://github.com/kantord/tauler/compare/tauler-v0.3.1...tauler-v0.3.2) - 2026-09-08

### Added

- paint background for workspaces area ([#535](https://github.com/kantord/tauler/pull/535))

### Fixed

- *(deps)* update rust crate cached to v4 ([#533](https://github.com/kantord/tauler/pull/533))
- *(deps)* update patch updates ([#532](https://github.com/kantord/tauler/pull/532))
- *(deps)* update rust crate takumi to v2.13.6 ([#507](https://github.com/kantord/tauler/pull/507))
- correct output DPR, primary-output, and gap-overflow bugs ([#529](https://github.com/kantord/tauler/pull/529))

## [0.3.1](https://github.com/kantord/tauler/compare/tauler-v0.3.0...tauler-v0.3.1) - 2026-09-06

### Added

- add <Workspaces /> wrapper ([#523](https://github.com/kantord/tauler/pull/523))
- add basic accesskit integration ([#505](https://github.com/kantord/tauler/pull/505))

### Fixed

- *(deps)* update takumi crates ([#520](https://github.com/kantord/tauler/pull/520))

## [0.3.0](https://github.com/kantord/tauler/compare/tauler-v0.2.5...tauler-v0.3.0) - 2026-09-03

### Fixed

- *(deps)* update rust crate takumi to v2.13.0 ([#504](https://github.com/kantord/tauler/pull/504))

## [0.2.5](https://github.com/kantord/tauler/compare/tauler-v0.2.4...tauler-v0.2.5) - 2026-08-30

### Other

- updated the following local packages: tauler-core

## [0.2.4](https://github.com/kantord/tauler/compare/tauler-v0.2.3...tauler-v0.2.4) - 2026-08-30

### Fixed

- *(deps)* update rust crate cached to v3 ([#482](https://github.com/kantord/tauler/pull/482))

## [0.2.3](https://github.com/kantord/tauler/compare/tauler-v0.2.2...tauler-v0.2.3) - 2026-08-29

### Added

- support svg screenshots ([#491](https://github.com/kantord/tauler/pull/491))

## [0.2.2](https://github.com/kantord/tauler/compare/tauler-v0.2.1...tauler-v0.2.2) - 2026-08-28

### Fixed

- *(deps)* update rust crate takumi to v2.12.0 ([#480](https://github.com/kantord/tauler/pull/480))

## [0.2.1](https://github.com/kantord/tauler/compare/tauler-v0.2.0...tauler-v0.2.1) - 2026-08-26

### Fixed

- *(deps)* update rust crate takumi to v2.11.0 ([#477](https://github.com/kantord/tauler/pull/477))
- *(deps)* update rust crate optative-script to v0.0.11 ([#476](https://github.com/kantord/tauler/pull/476))

### Other

- *(deps)* lock file maintenance ([#474](https://github.com/kantord/tauler/pull/474))
- *(deps)* update dependency rust to v1.98.0 ([#472](https://github.com/kantord/tauler/pull/472))

## [0.2.0](https://github.com/kantord/tauler/compare/tauler-v0.1.10...tauler-v0.2.0) - 2026-08-23

### Added

- use "real" optative on landing page demo ([#468](https://github.com/kantord/tauler/pull/468))
- support .op.mdx files ([#467](https://github.com/kantord/tauler/pull/467))
- support custom font rules ([#463](https://github.com/kantord/tauler/pull/463))

### Fixed

- stop release-plz sweeping tauler-ui-macro's version ([#465](https://github.com/kantord/tauler/pull/465))

## [0.1.10](https://github.com/kantord/tauler/compare/tauler-v0.1.9...tauler-v0.1.10) - 2026-08-22

### Added

- support extra fonts ([#459](https://github.com/kantord/tauler/pull/459))

## [0.1.9](https://github.com/kantord/tauler/compare/tauler-v0.1.8...tauler-v0.1.9) - 2026-08-22

### Added

- make it easy to make anything reconcilable ([#447](https://github.com/kantord/tauler/pull/447))

### Fixed

- refuse to start on an unusable theme.file ([#449](https://github.com/kantord/tauler/pull/449))

## [0.1.8](https://github.com/kantord/tauler/compare/tauler-v0.1.7...tauler-v0.1.8) - 2026-08-19

### Fixed

- *(deps)* update rust crate takumi to v2.10.0 ([#401](https://github.com/kantord/tauler/pull/401))

### Other

- *(deps)* lock file maintenance ([#436](https://github.com/kantord/tauler/pull/436))
- add a basic landing page ([#427](https://github.com/kantord/tauler/pull/427))

## [0.1.7](https://github.com/kantord/tauler/compare/tauler-v0.1.6...tauler-v0.1.7) - 2026-08-18

### Added

- add aerospace support ([#414](https://github.com/kantord/tauler/pull/414))
- add basic web support ([#415](https://github.com/kantord/tauler/pull/415))

### Fixed

- *(deps)* update patch updates ([#419](https://github.com/kantord/tauler/pull/419))

### Other

- . ([#423](https://github.com/kantord/tauler/pull/423))

## [0.1.6](https://github.com/kantord/tauler/compare/tauler-v0.1.5...tauler-v0.1.6) - 2026-08-17

### Fixed

- tear down modules before re-exec ([#411](https://github.com/kantord/tauler/pull/411))
- *(deps)* pin dependencies ([#407](https://github.com/kantord/tauler/pull/407))
- *(deps)* update takumi crates ([#405](https://github.com/kantord/tauler/pull/405))

### Other

- sync intra-workspace version requirements in the release PR ([#413](https://github.com/kantord/tauler/pull/413))
- *(deps)* lock file maintenance ([#412](https://github.com/kantord/tauler/pull/412))
- *(deps)* update rust crate criterion to 0.8.2 ([#410](https://github.com/kantord/tauler/pull/410))
- improve render timing ([#406](https://github.com/kantord/tauler/pull/406))
- improve repaint scheduling ([#400](https://github.com/kantord/tauler/pull/400))

## [0.1.5](https://github.com/kantord/tauler/compare/tauler-v0.1.4...tauler-v0.1.5) - 2026-08-15

### Added

- add rotary knob component ([#399](https://github.com/kantord/tauler/pull/399))
- add slider component ([#396](https://github.com/kantord/tauler/pull/396))

### Other

- add more fixtures ([#386](https://github.com/kantord/tauler/pull/386))

## [0.1.3](https://github.com/kantord/tauler/compare/tauler-v0.1.2...tauler-v0.1.3) - 2026-08-14

### Added

- add accumulator tool ([#379](https://github.com/kantord/tauler/pull/379))

### Other

- add a showcase scenario + small fixes ([#378](https://github.com/kantord/tauler/pull/378))
- add component kinds ([#374](https://github.com/kantord/tauler/pull/374))
- retire spec.md into ADRs, the docs site and module docs ([#373](https://github.com/kantord/tauler/pull/373))
- run tauler against real desktop in container ([#368](https://github.com/kantord/tauler/pull/368))

## [0.1.2](https://github.com/kantord/tauler/compare/tauler-v0.1.1...tauler-v0.1.2) - 2026-08-13

### Added

- improve i3 layout ergonomics ([#364](https://github.com/kantord/tauler/pull/364))
- simplify gaps policy ([#361](https://github.com/kantord/tauler/pull/361))

### Fixed

- *(deps)* update rust crate takumi to 2.7.2 ([#362](https://github.com/kantord/tauler/pull/362))
- *(deps)* update takumi crates ([#360](https://github.com/kantord/tauler/pull/360))

### Other

- migrate spec.md to individual adr files
- document i3 layout system ([#365](https://github.com/kantord/tauler/pull/365))
- *(deps)* lock file maintenance ([#353](https://github.com/kantord/tauler/pull/353))

## [0.1.1](https://github.com/kantord/tauler/compare/tauler-v0.1.0...tauler-v0.1.1) - 2026-08-12

### Added

- expose the wallpaper behind a panel as a root-bg image ([#358](https://github.com/kantord/tauler/pull/358))
- support background surfaces ([#354](https://github.com/kantord/tauler/pull/354))

### Fixed

- *(deps)* update rust crate zbus to 5.19.0 ([#357](https://github.com/kantord/tauler/pull/357))
