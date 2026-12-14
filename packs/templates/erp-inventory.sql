-- @title: ERP — Inventory, Categories & Stock Adjustments
-- @category: ERP Inventory
-- @description: Product/pharmacy stock catalog, categories, reorder levels, pricing, and stock movements (distilled from Sirius2 softcoin_inventory).

CREATE TABLE inventory_categories (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    description TEXT,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive'))
);

CREATE TABLE inventory_items (
    id TEXT PRIMARY KEY,
    item_code TEXT NOT NULL UNIQUE,
    item_name TEXT NOT NULL,
    category_id TEXT REFERENCES inventory_categories(id),
    sku TEXT,
    barcode TEXT,
    unit TEXT NOT NULL DEFAULT 'unit',
    quantity_in_stock INTEGER NOT NULL DEFAULT 0 CHECK (quantity_in_stock >= 0),
    reorder_level INTEGER NOT NULL DEFAULT 10 CHECK (reorder_level >= 0),
    buy_price REAL NOT NULL DEFAULT 0 CHECK (buy_price >= 0),
    sale_price REAL NOT NULL DEFAULT 0 CHECK (sale_price >= 0),
    expiry_date TEXT,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive'))
);

CREATE TABLE stock_adjustments (
    id TEXT PRIMARY KEY,
    item_id TEXT NOT NULL REFERENCES inventory_items(id),
    adjustment_type TEXT NOT NULL CHECK (adjustment_type IN ('restock', 'sale', 'damage', 'transfer', 'audit')),
    quantity_delta INTEGER NOT NULL,
    reason TEXT NOT NULL,
    recorded_by TEXT NOT NULL,
    adjusted_at TEXT NOT NULL
);
