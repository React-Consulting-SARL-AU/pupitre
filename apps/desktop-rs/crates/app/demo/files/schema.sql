-- The shop's ledger
CREATE TABLE IF NOT EXISTS orders (
    id         SERIAL PRIMARY KEY,
    total      NUMERIC(10, 2) NOT NULL DEFAULT 0,
    paid       BOOLEAN NOT NULL DEFAULT FALSE,
    placed_at  TIMESTAMPTZ NOT NULL DEFAULT now()
);

CREATE INDEX orders_placed_at ON orders (placed_at DESC);

SELECT date_trunc('day', placed_at) AS day, count(*) AS orders, sum(total) AS total
FROM orders
WHERE paid = TRUE AND placed_at > now() - INTERVAL '7 days'
GROUP BY 1
ORDER BY 1 DESC;
