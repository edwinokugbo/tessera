-- @title: ERP — Customers, Receivables, Payables & Purchase Orders
-- @category: ERP Finance
-- @description: Customer directory, accounts receivable invoices, vendor bills payable, and purchase orders (distilled from Sirius2 acct_*).

CREATE TABLE customers (
    id TEXT PRIMARY KEY,
    company TEXT,
    first_name TEXT NOT NULL,
    last_name TEXT NOT NULL,
    email TEXT,
    phone TEXT NOT NULL,
    city TEXT,
    credit_limit REAL NOT NULL DEFAULT 0 CHECK (credit_limit >= 0),
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active', 'inactive'))
);

CREATE TABLE accounts_receivable (
    id TEXT PRIMARY KEY,
    invoice_number TEXT NOT NULL UNIQUE,
    customer_id TEXT NOT NULL REFERENCES customers(id),
    invoice_amount REAL NOT NULL CHECK (invoice_amount > 0),
    tax REAL NOT NULL DEFAULT 0 CHECK (tax >= 0),
    discount REAL NOT NULL DEFAULT 0 CHECK (discount >= 0),
    net_amount REAL NOT NULL CHECK (net_amount >= 0),
    due_date TEXT NOT NULL,
    payment_status TEXT NOT NULL DEFAULT 'pending' CHECK (payment_status IN ('pending', 'paid', 'overdue')),
    owner_id TEXT NOT NULL,
    notes TEXT
);

CREATE TABLE accounts_payable (
    id TEXT PRIMARY KEY,
    bill_number TEXT NOT NULL UNIQUE,
    vendor_name TEXT NOT NULL,
    po_number TEXT,
    bill_amount REAL NOT NULL CHECK (bill_amount > 0),
    due_date TEXT NOT NULL,
    payment_status TEXT NOT NULL DEFAULT 'pending' CHECK (payment_status IN ('pending', 'paid', 'overdue')),
    owner_id TEXT NOT NULL,
    notes TEXT
);

CREATE TABLE purchase_orders (
    id TEXT PRIMARY KEY,
    po_number TEXT NOT NULL UNIQUE,
    vendor_name TEXT NOT NULL,
    order_amount REAL NOT NULL CHECK (order_amount > 0),
    due_date TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'active', 'paid', 'inactive')),
    created_by TEXT NOT NULL,
    notes TEXT
);
