BEGIN TRANSACTION;
CREATE TABLE readings (
    id INTEGER PRIMARY KEY,
    utc_ticks INTEGER NOT NULL, offset_minutes INTEGER NOT NULL,
    local_day INTEGER NOT NULL, state TEXT NOT NULL, percent INTEGER,
    remaining_mwh INTEGER, full_mwh INTEGER, design_mwh INTEGER,
    rate_mw INTEGER, voltage_mv INTEGER, cycles INTEGER, temperature_c REAL,
    online INTEGER, device TEXT, manufacturer TEXT, chemistry TEXT,
    remaining_seconds INTEGER, critical INTEGER NOT NULL, break_before INTEGER NOT NULL,
    is_event INTEGER NOT NULL DEFAULT 0
);
INSERT INTO "readings" VALUES(1,639340883400000123,180,20261228,'Discharging',74,37500,51000,53000,-17300,11300,60,31.125,0,'Совместимость','ACME','LION',3450,0,1,0);
CREATE INDEX by_time ON readings(utc_ticks);
CREATE INDEX by_day ON readings(local_day, utc_ticks DESC, id DESC)
WHERE full_mwh > 0;
COMMIT;
PRAGMA user_version=1;
