-- Shareable measurement records (schema viaform.measure/1, the output of
-- MeasureRecord::shareable() in the measure crate), pooled for the common
-- model. Only envelope fields are columns; the rest stays as sent.
CREATE TABLE measure_records (
    user_id         text NOT NULL REFERENCES users (id),
    record_id       text NOT NULL,
    schema          text NOT NULL,
    kind            text NOT NULL,
    consent_version text NOT NULL,
    payload         jsonb NOT NULL,
    received_at     timestamptz NOT NULL DEFAULT now(),
    PRIMARY KEY (user_id, record_id)
);
CREATE INDEX measure_records_received ON measure_records (received_at);
CREATE INDEX measure_records_kind ON measure_records (kind);
