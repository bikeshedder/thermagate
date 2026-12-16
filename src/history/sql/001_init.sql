-- Times are unix seconds (UTC). Values are the integers of the CAN bus
-- (scaled by the param's scale), derived values scaled by their own.
--
-- The time series tables are clustered by time first: a flush appends at the
-- right edge of the B-tree and retention deletes at the left edge, so both
-- touch few pages and freed pages are reused.

-- device: Device::key() ("hg1") or "derived"; param: catalog or derived name
CREATE TABLE series (
    id INTEGER PRIMARY KEY,
    device TEXT NOT NULL,
    param TEXT NOT NULL,
    UNIQUE (device, param)
);

CREATE TABLE samples_1m (
    t INTEGER NOT NULL,
    series INTEGER NOT NULL,
    n INTEGER NOT NULL,
    min INTEGER NOT NULL,
    max INTEGER NOT NULL,
    sum INTEGER NOT NULL,
    PRIMARY KEY (t, series)
) WITHOUT ROWID;

CREATE TABLE samples_5m (
    t INTEGER NOT NULL,
    series INTEGER NOT NULL,
    n INTEGER NOT NULL,
    min INTEGER NOT NULL,
    max INTEGER NOT NULL,
    sum INTEGER NOT NULL,
    PRIMARY KEY (t, series)
) WITHOUT ROWID;

CREATE TABLE samples_1h (
    t INTEGER NOT NULL,
    series INTEGER NOT NULL,
    n INTEGER NOT NULL,
    min INTEGER NOT NULL,
    max INTEGER NOT NULL,
    sum INTEGER NOT NULL,
    PRIMARY KEY (t, series)
) WITHOUT ROWID;

-- transitions; raw NULL: unknown from here on (the gateway stopped)
CREATE TABLE states (
    t INTEGER NOT NULL,
    series INTEGER NOT NULL,
    raw INTEGER,
    PRIMARY KEY (t, series)
) WITHOUT ROWID;

-- counter values, written when they change
CREATE TABLE counters (
    t INTEGER NOT NULL,
    series INTEGER NOT NULL,
    raw INTEGER NOT NULL,
    PRIMARY KEY (t, series)
) WITHOUT ROWID;

-- the last known value of each setting: the 2 data bytes as u16
CREATE TABLE settings_current (
    device TEXT NOT NULL,
    param_id INTEGER NOT NULL,
    raw INTEGER NOT NULL,
    t INTEGER NOT NULL,
    PRIMARY KEY (device, param_id)
) WITHOUT ROWID;

-- source: 1 web, 2 Home Assistant, 3 another device on the bus, 4 detected
CREATE TABLE settings_log (
    t INTEGER NOT NULL,
    device TEXT NOT NULL,
    param_id INTEGER NOT NULL,
    old_raw INTEGER,
    new_raw INTEGER NOT NULL,
    source INTEGER NOT NULL
);
CREATE INDEX settings_log_t ON settings_log (t);

-- the heat pump's monthly statistics; month: YYYY-MM
CREATE TABLE device_months (
    family TEXT NOT NULL,
    month TEXT NOT NULL,
    kwh INTEGER NOT NULL,
    PRIMARY KEY (family, month)
) WITHOUT ROWID;

CREATE TABLE meta (
    key TEXT PRIMARY KEY,
    value INTEGER
) WITHOUT ROWID;
