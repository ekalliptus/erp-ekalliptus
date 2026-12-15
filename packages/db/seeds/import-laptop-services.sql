-- Loads the laptop repair catalog (packages/db/seeds/laptop-service-catalog.json) into the schema of
-- 20261215_service_pricing.sql. Replace the marker on the `INSERT INTO laptop_seed` line
-- with a JSON literal (for example
-- '<contents of the file>'::jsonb) and run the result in one transaction with ON_ERROR_STOP on.
--
-- Safe to run again: rows that already exist by code or SKU are left exactly as the Owner has them.
-- A SKU that belongs to some other item (a product with the same code) stops the whole import.

DROP TABLE IF EXISTS laptop_seed;
CREATE TEMP TABLE laptop_seed (doc jsonb);
INSERT INTO laptop_seed VALUES (__CATALOG_JSON__);

DO $$
BEGIN
  IF (SELECT doc->>'version' FROM laptop_seed) IS DISTINCT FROM '1' THEN
    RAISE EXCEPTION 'Katalog jasa tidak dikenal: version harus 1.';
  END IF;
  IF (SELECT count(*) FROM laptop_seed, jsonb_array_elements(doc->'services')) <> 18 THEN
    RAISE EXCEPTION 'Katalog jasa harus memuat 18 layanan.';
  END IF;
END $$;

DROP TABLE IF EXISTS laptop_seed_conflicts;
CREATE TEMP TABLE laptop_seed_conflicts AS
SELECT s->>'sku' AS sku, i.name AS existing_name, i.item_type AS existing_type
FROM laptop_seed, jsonb_array_elements(doc->'services') s
JOIN inventory_items i ON i.sku = s->>'sku'
WHERE i.item_type IS DISTINCT FROM 'service';

DO $$
DECLARE
  conflict record;
BEGIN
  SELECT * INTO conflict FROM laptop_seed_conflicts LIMIT 1;
  IF FOUND THEN
    RAISE EXCEPTION 'SKU % sudah dipakai oleh % (%) dan tidak bisa dipakai untuk jasa.',
      conflict.sku, conflict.existing_name, conflict.existing_type;
  END IF;
END $$;

INSERT INTO service_categories (code, name, sort_order)
SELECT c->>'code', c->>'name', (c->>'sort_order')::int
FROM laptop_seed, jsonb_array_elements(doc->'categories') WITH ORDINALITY AS t(c, pos)
ON CONFLICT (code) DO NOTHING;

INSERT INTO modifier_groups (code, name, scope, selection, is_required, max_select, sort_order)
SELECT g->>'code', g->>'name', g->>'scope', g->>'selection', (g->>'required')::boolean,
       (g->>'max_select')::int, pos - 1
FROM laptop_seed, jsonb_array_elements(doc->'modifier_groups') WITH ORDINALITY AS t(g, pos)
ON CONFLICT (code) DO NOTHING;

-- One default per group: options are inserted in file order, and the unique index on the default
-- is checked at the end of the statement, so a group never holds two defaults while it runs.
INSERT INTO modifier_options (group_id, code, name, adjustment_type, amount, percent_bp, extra_minutes,
                              difficulty_points, is_default, sort_order)
SELECT g.id, o->>'code', o->>'name', o->>'adjustment_type', (o->>'amount')::bigint,
       (o->>'percent_bp')::int, (o->>'extra_minutes')::int, (o->>'difficulty_points')::int,
       (o->>'is_default')::boolean, pos - 1
FROM laptop_seed
CROSS JOIN LATERAL jsonb_array_elements(doc->'modifier_groups') AS grp
CROSS JOIN LATERAL jsonb_array_elements(grp->'options') WITH ORDINALITY AS t(o, pos)
JOIN modifier_groups g ON g.code = grp->>'code'
ON CONFLICT (group_id, code) DO NOTHING;

INSERT INTO inventory_items (sku, name, unit, cost_price, sell_price, min_stock, item_type,
                             allow_custom_price, service_category_id, base_minutes,
                             difficulty_points, diagnosis_required)
SELECT s->>'sku', s->>'name', 'jasa', 0, (s->>'base_price')::bigint, 0, 'service', false,
       c.id, (s->>'base_minutes')::int, (s->>'difficulty_points')::int,
       (s->>'diagnosis_required')::boolean
FROM laptop_seed, jsonb_array_elements(doc->'services') s
LEFT JOIN service_categories c ON c.code = s->>'category'
ON CONFLICT (sku) DO NOTHING;

-- Groups are listed for a service in file order, and every service gets the same order on screen.
INSERT INTO service_modifier_groups (service_id, group_id, sort_order)
SELECT i.id, g.id, pos - 1
FROM laptop_seed
CROSS JOIN LATERAL jsonb_array_elements(doc->'services') AS s
CROSS JOIN LATERAL jsonb_array_elements_text(s->'modifier_groups') WITH ORDINALITY AS t(code, pos)
JOIN inventory_items i ON i.sku = s->>'sku' AND i.item_type = 'service'
JOIN modifier_groups g ON g.code = t.code
ON CONFLICT (service_id, group_id) DO NOTHING;
