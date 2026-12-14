-- @title: HMS — Cashier Till & HMO Providers
-- @category: HMS Billing
-- @description: Hospital front-desk cashier till receipts/refunds and HMO master directory (distilled from Sirius2 cashier_till & hmo_master_list).

CREATE TABLE hmo_providers (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    contact_phone TEXT,
    contact_email TEXT,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive'))
);

CREATE TABLE cashier_till (
    id TEXT PRIMARY KEY,
    till_date TEXT NOT NULL,
    patient_or_customer TEXT NOT NULL,
    cashier_id TEXT NOT NULL,
    transaction_type TEXT NOT NULL DEFAULT 'receipt' CHECK (transaction_type IN ('receipt', 'refund', 'expense')),
    amount REAL NOT NULL CHECK (amount > 0),
    payment_method TEXT NOT NULL DEFAULT 'cash' CHECK (payment_method IN ('cash', 'card', 'bank_transfer', 'hmo', 'mobile_money')),
    status TEXT NOT NULL DEFAULT 'paid' CHECK (status IN ('paid', 'pending')),
    notes TEXT
);
