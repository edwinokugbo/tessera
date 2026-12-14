-- @title: ERP — Multi-Warehouse Stock, Movements & Audits
-- @category: ERP Inventory
-- @description: Multi-location warehouses, per-warehouse stock balances, batch/expiry inventory movements, and cycle-count audits (from public_supabase_schema).

CREATE TABLE warehouses (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    location TEXT,
    is_default BOOLEAN NOT NULL DEFAULT false,
    is_active BOOLEAN NOT NULL DEFAULT true
);

CREATE TABLE warehouse_stock (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    warehouse_id TEXT NOT NULL REFERENCES warehouses(id),
    product_id TEXT NOT NULL,
    quantity REAL NOT NULL DEFAULT 0
);

CREATE TABLE inventory_movements (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    warehouse_id TEXT REFERENCES warehouses(id),
    movement_type TEXT NOT NULL CHECK (movement_type IN ('in', 'out', 'adjustment', 'transfer', 'return')),
    quantity_delta REAL NOT NULL,
    quantity_after REAL NOT NULL,
    reason TEXT,
    reference_type TEXT,
    reference_id TEXT,
    batch_number TEXT,
    expires_at TEXT,
    created_by TEXT NOT NULL
);

CREATE TABLE inventory_audits (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    product_id TEXT NOT NULL,
    warehouse_id TEXT REFERENCES warehouses(id),
    movement_id TEXT REFERENCES inventory_movements(id),
    counted_quantity REAL NOT NULL,
    system_quantity REAL NOT NULL,
    variance REAL NOT NULL,
    status TEXT NOT NULL DEFAULT 'draft' CHECK (status IN ('draft', 'pending_approval', 'approved', 'rejected')),
    notes TEXT,
    created_by TEXT NOT NULL,
    approved_by TEXT,
    approved_at TEXT
);
