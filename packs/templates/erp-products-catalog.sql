-- @title: ERP — Product Catalog, Pricing & Bin Locations
-- @category: ERP Inventory
-- @description: Multi-warehouse product catalog with SKU, barcode, bin location, cost/selling pricing, reorder levels, and composite item support (from public_supabase_schema).

CREATE TABLE products (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    warehouse_id TEXT,
    name TEXT NOT NULL,
    sku TEXT,
    barcode TEXT,
    category TEXT,
    unit TEXT NOT NULL DEFAULT 'pcs',
    cost_price REAL NOT NULL DEFAULT 0 CHECK (cost_price >= 0),
    selling_price REAL NOT NULL DEFAULT 0 CHECK (selling_price >= 0),
    stock_quantity REAL NOT NULL DEFAULT 0,
    low_stock_threshold REAL NOT NULL DEFAULT 0 CHECK (low_stock_threshold >= 0),
    reorder_quantity REAL DEFAULT 0 CHECK (reorder_quantity >= 0),
    bin_location TEXT,
    weight REAL,
    dimensions TEXT,
    is_composite BOOLEAN NOT NULL DEFAULT false,
    is_active BOOLEAN NOT NULL DEFAULT true,
    description TEXT,
    images JSON DEFAULT '[]'
);
