-- @title: ERP — CRM Contacts & Follow-Up Notes
-- @category: ERP CRM
-- @description: Lead/customer contact pipeline and interaction notes (distilled from Sirius2 crm_*).

CREATE TABLE crm_contacts (
    id TEXT PRIMARY KEY,
    full_name TEXT NOT NULL,
    company TEXT,
    email TEXT,
    phone TEXT,
    status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('pending', 'active', 'inactive')),
    owner_id TEXT NOT NULL,
    notes TEXT
);

CREATE TABLE crm_contact_notes (
    id TEXT PRIMARY KEY,
    contact_id TEXT NOT NULL REFERENCES crm_contacts(id),
    note_date TEXT NOT NULL,
    summary TEXT NOT NULL,
    created_by TEXT NOT NULL
);
