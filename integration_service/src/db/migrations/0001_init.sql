CREATE TABLE IF NOT EXISTS raw_data (
    id            BIGSERIAL PRIMARY KEY,
    -- JSON `timestamp`（encrypter BIGINT unix 秒）轉成 TIMESTAMPTZ
    recorded_at   TIMESTAMPTZ NOT NULL,
    -- JSON `cipher` hex 解碼後的 CompressedFheUint16 位元組
    value         BYTEA NOT NULL,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE TABLE IF NOT EXISTS calculation_jobs (
    id            BIGSERIAL PRIMARY KEY,
    raw_data_id   BIGINT NOT NULL UNIQUE REFERENCES raw_data (id) ON DELETE CASCADE,
    status        TEXT NOT NULL DEFAULT 'pending',
    attempts      INTEGER NOT NULL DEFAULT 0,
    locked_by     TEXT,
    lease_until   TIMESTAMPTZ,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT now(),
    started_at    TIMESTAMPTZ,
    finished_at   TIMESTAMPTZ,
    CONSTRAINT calculation_jobs_status_check
        CHECK (status IN ('pending', 'leased', 'succeeded', 'failed')),
    CONSTRAINT calculation_jobs_attempts_check
        CHECK (attempts >= 0)
);

CREATE TABLE IF NOT EXISTS calculation_results (
    id                BIGSERIAL PRIMARY KEY,
    sum               BYTEA NOT NULL,
    average           BYTEA NOT NULL,
    variance          BYTEA NOT NULL,
    start_timestamp   TIMESTAMPTZ NOT NULL,
    end_timestamp     TIMESTAMPTZ NOT NULL,
    created_at        TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX IF NOT EXISTS idx_raw_data_recorded_at ON raw_data (recorded_at, id);
CREATE INDEX IF NOT EXISTS idx_jobs_claim
    ON calculation_jobs (status, lease_until, id);
