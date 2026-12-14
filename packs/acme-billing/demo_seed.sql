INSERT INTO vendors (id, name, region, contact_email) VALUES ('vnd-1', 'Northwind Logistics', 'accra', 'ap@northwind.example');
INSERT INTO vendors (id, name, region, contact_email) VALUES ('vnd-2', 'Helios Cloud Systems', 'london', 'billing@helios.example');
INSERT INTO invoices (id, vendor_id, owner_id, amount, status, due_date) VALUES ('inv-1001', 'vnd-1', 'demo-user-a', 1450.00, 'overdue', '2026-01-15');
INSERT INTO invoices (id, vendor_id, owner_id, amount, status, due_date) VALUES ('inv-1002', 'vnd-2', 'demo-user-b', 2200.00, 'pending', '2026-02-20');
INSERT INTO invoices (id, vendor_id, owner_id, amount, status, due_date) VALUES ('inv-1003', 'vnd-1', 'demo-user-a', 650.00, 'paid', '2026-01-05');
