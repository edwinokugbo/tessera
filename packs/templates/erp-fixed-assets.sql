-- @title: ERP — Fixed Assets & Depreciation Schedule
-- @category: ERP Finance
-- @description: Capital asset register, straight-line/declining depreciation tracking, and monthly depreciation schedules (from public_supabase_schema).

CREATE TABLE fixed_assets (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT,
    serial_number TEXT,
    code TEXT,
    asset_account_id TEXT,
    expense_account_id TEXT,
    accumulated_depreciation_account_id TEXT,
    purchase_date TEXT NOT NULL,
    cost REAL NOT NULL DEFAULT 0 CHECK (cost >= 0),
    salvage_value REAL DEFAULT 0 CHECK (salvage_value >= 0),
    life_years INTEGER NOT NULL DEFAULT 1 CHECK (life_years >= 1),
    depreciation_method TEXT NOT NULL DEFAULT 'straight_line' CHECK (depreciation_method IN ('straight_line', 'declining_balance', 'units_of_production')),
    depreciation_start_date TEXT,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'disposed', 'fully_depreciated', 'inactive'))
);

CREATE TABLE asset_depreciation_schedule (
    id TEXT PRIMARY KEY,
    business_id TEXT NOT NULL,
    asset_id TEXT NOT NULL REFERENCES fixed_assets(id),
    schedule_date TEXT NOT NULL,
    amount REAL NOT NULL CHECK (amount >= 0),
    journal_entry_id TEXT,
    posted BOOLEAN NOT NULL DEFAULT false
);
