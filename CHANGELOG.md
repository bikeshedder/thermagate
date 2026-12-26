# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Upgrading from 0.2 needs a few manual steps to keep the Home Assistant
history: see "Upgrading from thermagate 0.2" in the README.

### Changed

- The device menus are per device: the heat pump's at `/heat-pump`, each
  external mixer's at `/mixer-1`, `/mixer-2` … for every mixer the bus scan
  finds, numbered as in the RoCon menu (HC2/HCM2 is Mixer 1).
- Time programs are edited as a week: the three switching cycles of each
  day as fixed periods, dragged or typed, for single days or Mon–Fri,
  Sat–Sun and the whole week, with the setpoints they heat to beside them.
  Saving writes only the cycles that changed; Factory settings restores the
  controller's defaults. Party and Absent get a duration and Start / End
  now, Holiday and Public holiday a calendar. A page with unsaved changes
  can't be left until they are saved or reset.
- The web interface shows a 24-hour clock in every language, and ISO dates
  (2026-12-16) in English.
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
- thermagate picks the params itself: the values of the Information and
  statistics menus (plus `current_error` and `room_temp`) are read every
  `[query] interval`, recorded and published as sensors; the settings are
  read every `[query] settings_interval` (default: an hour) and their
  changes logged; a few settings are published as controls (operating
  mode, temperature targets, 1× hot water, party, absent). `[[params]]` is
  gone. Params seen on the bus are no longer announced.
- The derived values (delta T, heat output, supply deviation) are live
  values: in the web API (device `derived`), on MQTT and as Home Assistant
  sensors of HG1.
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
- Default config: `mode` and `status_compressor` are queried every 10 s, so
  short defrosts and compressor starts are counted.
- thermagate stops cleanly on SIGTERM and Ctrl-C.

### Added

- External electricity meters, read from MQTT (`[[meter]]`): power and
  counter, either derived from the other, as live values of the device
  `meter`. The history keeps them; the summaries (`electricity`) split the
  electricity and heat by mode, with a COP for heating, hot water and
  cooling (a defrost counted in the mode it interrupted).
- Live COPs with a meter (also in Home Assistant, and recorded): `cop`, the
  heat output now over the metered power now, while the compressor runs
  for a request, not in a defrost or the 2 minutes after it; `cop_run`, the heat over the electricity of the
  compressor's run so far – from its start through the pump's run-on,
  defrosts and the stops around them included – and after the run the last
  run's.
- Dashboard with a meter: the power draw and what is metered, the COP now
  while the compressor runs, the meter's COP for 24 h and 7 days, and
  today's electricity to 0.1 kWh. Today and the last 7 days show it by mode
  (heating, hot water, cooling, defrost, standby), the 7 days with the COP
  for heating and for hot water. The COP now and of the run show side by
  side. A COP card graphs either of the last 24 hours (Instant or
  Run), with the mode, and each day's COP (overall, heating, hot water) of
  the last 7; its axis ends at 8 at the latest, higher values are cut off.
  In it and in the History, a mode with a request is faint while the
  compressor is off.
- External temperature sensors over MQTT (`[[sensor]]`): live under the
  device `sensor`, recorded, with an offset per sensor.
- A heat meter from an external feed/return pair (`[[heat_meter]]`):
  `delta_t_ext` and `heat_power_ext`, next to the heat pump's own. With a
  meter its own COPs: `cop_ext`, `cop_run_ext`, `ext` in the summaries'
  `electricity`, `heatExt`/`copExt` per cycle.
- Heat outside the compressor's runs counts 0 in the summaries and cycles,
  unless the backup heater heats.
- A standby check (`/api/v1/history/standby`): with the pump running and
  nothing heating, the mean delta T of the heat pump's sensors and of the
  external pair – their offsets plus the heat lost in the outdoor unit –
  and the pair's loss in kW.
- The heat lost outside the compressor's runs, from the heat meter's pair:
  `standbyLoss` (kWh) in the summaries.
- A Sensors page (under Tools, with `[[sensor]]`): the sensors' values, the
  pair's delta T against the heat pump's over 24 hours, calibration of all
  sensors against a reference (picked by hand or the one closest to their
  mean) with the offsets to set, and the standby check.
  With a heat meter the dashboard shows the pair's heat and COPs, the heat
  pump's beside them.
- The compressor's cycles (`/api/v1/history/cycles`, and a card on the
  dashboard): each from its start through the pump's run-on, with mode,
  defrosts, heat and, with a meter, electricity and COP. The stops around a
  defrost – a moment before it, a pause of a few minutes after it – and a
  gateway restart of up to 2 minutes don't split a cycle. Nor does a blip of
  the compressor with no request, within a minute after a stop and up to a
  minute long: it is no start, in the summary and the live COP neither. A
  cycle that started before the time range and reaches into it is listed
  too. Each cycle lists its parts too: every defrost, from its start until
  the compressor heats again, and the runs between them; the card shows
  them with "Defrosts separately".
- The heat output of the heat pump alone (`heat_power_phx`), measured after
  the plate heat exchanger, before the backup heater.
- Jump to a page or a parameter from the search in the top bar (Ctrl+K / ⌘K):
  a parameter opens the page that lists it, scrolled to its highlighted row;
  one on no page opens the parameters table searched for it.
- The pages list their parameters as a table of labels and values. A click
  on one opens it in a dialog: beside each other its value – for a writable
  one the field to change it (a number with a known range on a gauge with
  −/+ steps, its ends and the factory setting marked), saved from there –
  and its name, device, CAN ID, range, steps and factory setting, then its
  history – the settings changes of a writable parameter, the last 24 hours
  of a recorded one. The parameters table opens the same details.
- A history in SQLite (`[history]`): every settings change with its old and
  new value and who made it (web, Home Assistant, the RoCon, or detected),
  and statistics of the recorded params: min/avg/max per minute (14 days),
  5 minutes (a year) and hour (forever), state transitions and counters.
  Derived values (delta T, heat output, deviation from the supply target)
  get statistics of their own. The heat pump's monthly statistics are kept
  beyond its 12 months. Samples are collected in RAM and written every
  15 minutes, which spares SD cards. The web API serves series, transitions, daily summaries
  (compressor starts and run time, defrosts, hot water cycles, energy, COP)
  and the settings log below `/api/v1/history` and `/api/v1/settings_log`.

- The web interface shows when each value was last read ("3 minutes ago"),
  in a parameter's details and as a column of the parameters table. The
  details also show the raw data bytes as the bus carried them. The gateway
  sends values as `{"Value": …, "at": <ms since 1970>, "raw": [hi, lo]}`,
  also in `/api/v1/params`.
- Writing params from the web interface and from Home Assistant: writable
  params become numbers, selects, switches and texts there. Each write is
  checked against the param's range and steps, then read back
  (`[query] write_settle`). Changes another device (the RoCon) writes are
  read back, too.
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
