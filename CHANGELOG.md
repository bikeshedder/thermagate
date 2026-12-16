# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Upgrading from 0.2 needs a few manual steps to keep the Home Assistant
history: see "Upgrading from thermagate 0.2" in the README.

### Changed

- MQTT and Home Assistant now use [heinzel-sdk](https://github.com/bikeshedder/heinzel)
  instead of `nrg`. Publishing resumes after a broker outage, and values are
  retried when the outgoing queue was full.
- New MQTT topics: `<id>/state/<device>/<param>`, with plain payloads, and
  `<id>/availability`. Unknown values are an empty payload.
- Home Assistant: one device per CAN device (device discovery), identified
  by CAN address and param ID, below a gateway device with a "CAN bus"
  connectivity sensor. Measurements have state classes, so they show up in
  statistics; energy counters work in the Energy dashboard. Settings
  (writable params) keep their history but get no statistics. On/off params
  are `binary_sensor.*`.
- Only the params configured in `[[params]]` are published, each with its
  own query interval. Params seen on the bus are no longer announced.
- New configuration layout: `[device]`, `[mqtt]` and `[home_assistant]`.
  `thermagate check-config` lists what moved.
- Rust 1.100 is required.
- The web UI is built with [Kiesel UI](https://github.com/bikeshedder/kiesel)
  on SolidJS 2 instead of SUID (Material UI): a sidebar with the catalog's
  pages, light and dark, English and German. Building it needs Bun and a
  Kiesel checkout in `kiesel/` (see CONTRIBUTING.md).
- Values show the catalog's units and enum labels in the interface language.
- Web UI: each mixer gets a section of its own in the sidebar instead of
  sitting below "Terminal".
- Web UI: a page reads its params when it opens, unless their value is
  younger than `[query] max_age` (default 60 s).
- CAN monitor: filters by sender, receiver, type and parameter apply to the
  recorded messages, and it keeps the last 2000.

### Added

- Statistics › Month › CoP: the heat pump's energy divided by the
  electrical energy, per month and for the year.
- `thermagate migrate-hass` removes the Home Assistant entities of 0.2, so
  the new ones keep their entity IDs and history.
- Bus scan like the RoCon's: at startup thermagate finds the heat
  generators, mixer modules and operating modules on the bus, and only
  queries and publishes the params of the found ones. Their software version
  shows in Home Assistant. The new "Bus scan" page shows the result and
  scans again.

### Fixed

- Volume flows in liters per hour are published as m³/h for integer params,
  too (`v`).
- Temperature differences in kelvin are announced as `temperature_delta`
  instead of `temperature`.
- Home Assistant entity names use the configured `language`; they were
  always German.
- CAN monitor: the sender and receiver filters never matched a message.
- Web UI: a param the device doesn't answer shows "No answer" instead of a
  spinner that never stops.

## [0.2.2] - 2026-03-11

- Add support for non-integer query interval and timeout config values.

## [0.2.1] - 2026-03-11

- Add timeout when reading parameters. This fixes an issue where a non
  existing device or parameter would end up stalling the queries.

## [0.2.0] - 2026-02-14

- Announce query parameters on gateway start
- Update dependencies
- Add build for AArch64 binary (ARM64)

## [0.1.1] - 2025-02-08

### Fixed

- Automatic reconnect to MQTT broker.

### Removed

- Obsolete `can-can` command.

## [0.1.0] - 2025-01-17

### Added

- Initial release

[unreleased]: https://github.com/bikeshedder/thermagate/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/bikeshedder/thermagate/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/bikeshedder/thermagate/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/bikeshedder/thermagate/releases/tag/v0.1.0
