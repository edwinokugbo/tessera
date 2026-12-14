-- MariaDB dump 10.19  Distrib 10.4.27-MariaDB, for Win64 (AMD64)
--
-- Host: localhost    Database: medikaln_saasdb
-- ------------------------------------------------------
-- Server version	10.4.27-MariaDB

/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!40101 SET @OLD_CHARACTER_SET_RESULTS=@@CHARACTER_SET_RESULTS */;
/*!40101 SET @OLD_COLLATION_CONNECTION=@@COLLATION_CONNECTION */;
/*!40101 SET NAMES utf8mb4 */;
/*!40103 SET @OLD_TIME_ZONE=@@TIME_ZONE */;
/*!40103 SET TIME_ZONE='+00:00' */;
/*!40014 SET @OLD_UNIQUE_CHECKS=@@UNIQUE_CHECKS, UNIQUE_CHECKS=0 */;
/*!40014 SET @OLD_FOREIGN_KEY_CHECKS=@@FOREIGN_KEY_CHECKS, FOREIGN_KEY_CHECKS=0 */;
/*!40101 SET @OLD_SQL_MODE=@@SQL_MODE, SQL_MODE='NO_AUTO_VALUE_ON_ZERO' */;
/*!40111 SET @OLD_SQL_NOTES=@@SQL_NOTES, SQL_NOTES=0 */;

--
-- Table structure for table `accounts`
--

DROP TABLE IF EXISTS `accounts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `accounts` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `account_code` varchar(20) NOT NULL,
  `name` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `account_type` varchar(10) NOT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `name` (`name`),
  KEY `account_code` (`account_code`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_accountingsettings`
--

DROP TABLE IF EXISTS `acct_accountingsettings`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_accountingsettings` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL,
  `default_currency` int(11) DEFAULT NULL,
  `second_currency` int(11) DEFAULT NULL,
  `third_currency` int(11) DEFAULT NULL,
  `show_account_numbers` tinyint(4) NOT NULL DEFAULT 0,
  `auto_post_bills_to_journal` int(11) DEFAULT NULL,
  `auto_post_pos_sales` tinyint(4) NOT NULL DEFAULT 0,
  `post_to_ledger` enum('instant','daily','weekly','biweekly','monthly','quarterly','yearly') NOT NULL DEFAULT 'daily',
  `default_account_receivable` int(11) DEFAULT NULL,
  `default_account_payable` int(11) DEFAULT NULL,
  `default_product_sales` int(11) DEFAULT NULL,
  `default_service_sales` int(11) DEFAULT NULL,
  `inventory_asset_account` int(11) NOT NULL DEFAULT 0,
  `main_cash_account` int(11) NOT NULL DEFAULT 0,
  `main_card_account` int(11) DEFAULT NULL,
  `opening_equity_account` int(11) DEFAULT NULL,
  `default_expense_account` int(11) DEFAULT NULL,
  `default_inventory_account` int(11) DEFAULT NULL,
  `default_cost_of_goods_sold` int(11) DEFAULT NULL,
  `invoice_message` tinytext DEFAULT NULL,
  `receipt_message` tinytext DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_accountspayable`
--

DROP TABLE IF EXISTS `acct_accountspayable`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_accountspayable` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `bill_number` int(11) NOT NULL,
  `po_number` varchar(50) DEFAULT NULL,
  `bill_from_id` int(11) NOT NULL,
  `bill_from` text DEFAULT NULL,
  `vendor_id` int(11) DEFAULT NULL,
  `vendor_name` varchar(255) NOT NULL,
  `bill_amount` decimal(15,2) NOT NULL,
  `tax` decimal(12,2) DEFAULT NULL,
  `discount` decimal(12,2) DEFAULT NULL,
  `net` decimal(15,2) DEFAULT NULL,
  `due_date` date NOT NULL,
  `payment_status` enum('Unpaid','Paid') NOT NULL DEFAULT 'Unpaid',
  `bill_details` text DEFAULT NULL,
  `note` text DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `currency` int(11) DEFAULT NULL,
  `terms` varchar(12) NOT NULL DEFAULT 'onreceipt',
  `location` varchar(25) DEFAULT NULL,
  `status` set('draft','posted') NOT NULL DEFAULT 'draft',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_accountsreceivable`
--

DROP TABLE IF EXISTS `acct_accountsreceivable`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_accountsreceivable` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `invoice_number` int(11) NOT NULL,
  `po_number` varchar(20) DEFAULT NULL,
  `bill_to_id` int(11) NOT NULL,
  `bill_to` text DEFAULT NULL,
  `customer_id` int(11) NOT NULL,
  `customer_name` varchar(255) NOT NULL,
  `invoice_amount` decimal(12,2) NOT NULL,
  `tax` decimal(12,2) DEFAULT NULL,
  `discount` decimal(10,2) DEFAULT NULL,
  `net` decimal(15,2) NOT NULL DEFAULT 0.00,
  `due_date` date NOT NULL,
  `payment_status` enum('Unpaid','Paid') NOT NULL DEFAULT 'Unpaid',
  `invoice_details` text DEFAULT NULL,
  `note` text DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` varchar(255) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `currency` int(11) DEFAULT NULL,
  `terms` varchar(12) NOT NULL DEFAULT 'onreceipt',
  `location` varchar(25) DEFAULT NULL,
  `status` enum('draft','posted') NOT NULL DEFAULT 'draft',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_accounttypes`
--

DROP TABLE IF EXISTS `acct_accounttypes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_accounttypes` (
  `id` tinyint(4) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `category` varchar(12) NOT NULL,
  `balance_sheet_acct` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  KEY `name` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=19 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_audittrail`
--

DROP TABLE IF EXISTS `acct_audittrail`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_audittrail` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `date_recorded` datetime NOT NULL DEFAULT current_timestamp(),
  `action_type` varchar(20) NOT NULL,
  `action` varchar(255) NOT NULL,
  `table_name` varchar(255) NOT NULL,
  `record_id` int(11) NOT NULL,
  `old_data` text DEFAULT NULL,
  `new_data` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_bankaccounts`
--

DROP TABLE IF EXISTS `acct_bankaccounts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_bankaccounts` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `account_number` varchar(50) NOT NULL,
  `company_id` int(11) NOT NULL,
  `bank_name` varchar(50) NOT NULL,
  `bank_address` varchar(255) DEFAULT NULL,
  `account_officer` varchar(50) DEFAULT NULL,
  `account_officer_phone` varchar(15) DEFAULT NULL,
  `account_officer_email` varchar(50) DEFAULT NULL,
  `routing_number` varchar(50) NOT NULL,
  `account_type` enum('Checking','Savings') NOT NULL,
  `balance` decimal(15,2) DEFAULT 0.00,
  `currency` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `created_at` timestamp NULL DEFAULT current_timestamp(),
  `updated_at` timestamp NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_bankreconciliations`
--

DROP TABLE IF EXISTS `acct_bankreconciliations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_bankreconciliations` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `bank_account_id` int(11) NOT NULL,
  `company_id` int(11) NOT NULL,
  `transaction_date` date NOT NULL,
  `transaction_type` enum('Deposit','Withdrawal','Check','Transfer') NOT NULL,
  `transaction_number` varchar(50) NOT NULL,
  `payee` varchar(255) DEFAULT NULL,
  `memo` varchar(255) DEFAULT NULL,
  `debit` decimal(15,2) DEFAULT 0.00,
  `credit` decimal(15,2) DEFAULT 0.00,
  `balance` decimal(15,2) DEFAULT 0.00,
  `currency` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `created_at` timestamp NULL DEFAULT current_timestamp(),
  `updated_at` timestamp NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  PRIMARY KEY (`id`),
  KEY `bank_account_id` (`bank_account_id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_banktransactions`
--

DROP TABLE IF EXISTS `acct_banktransactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_banktransactions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `bank_account_id` int(11) NOT NULL,
  `company_id` int(11) NOT NULL,
  `transaction_date` date NOT NULL,
  `description` varchar(255) NOT NULL,
  `reference` varchar(255) DEFAULT NULL,
  `withdrawal` decimal(15,2) DEFAULT 0.00,
  `deposit` decimal(15,2) DEFAULT 0.00,
  `currency` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`),
  KEY `bank_account_id` (`bank_account_id`),
  KEY `created_by` (`created_by`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_billingterms`
--

DROP TABLE IF EXISTS `acct_billingterms`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_billingterms` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `duration` smallint(6) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_billpayments`
--

DROP TABLE IF EXISTS `acct_billpayments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_billpayments` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `payment_number` int(11) DEFAULT NULL,
  `payment_date` date NOT NULL,
  `payment_amount` decimal(15,2) NOT NULL,
  `payment_method` varchar(15) NOT NULL DEFAULT 'cash',
  `reference` varchar(255) DEFAULT NULL,
  `bill_number` int(11) NOT NULL,
  `bill_id` int(11) NOT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_budgets`
--

DROP TABLE IF EXISTS `acct_budgets`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_budgets` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `account_number` int(11) NOT NULL,
  `period_start` date NOT NULL,
  `period_end` date NOT NULL,
  `budget_amount` decimal(15,2) NOT NULL DEFAULT 0.00,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `updated_by` varchar(255) DEFAULT NULL,
  `updated_date` timestamp NULL DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `fk_budget_chart_of_accounts` (`account_number`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_businesscontacts`
--

DROP TABLE IF EXISTS `acct_businesscontacts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_businesscontacts` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL DEFAULT 0,
  `contact_type` enum('customer','vendor','both') NOT NULL,
  `company` varchar(100) DEFAULT NULL,
  `dept` varchar(50) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `city` varchar(100) DEFAULT NULL,
  `state` varchar(30) DEFAULT NULL,
  `country` varchar(50) DEFAULT NULL,
  `zip_code` varchar(10) DEFAULT NULL,
  `website` varchar(255) DEFAULT NULL,
  `title` varchar(10) DEFAULT NULL,
  `first_name` varchar(50) NOT NULL,
  `middle_name` varchar(50) DEFAULT NULL,
  `last_name` varchar(50) NOT NULL,
  `suffix` varchar(10) DEFAULT NULL,
  `display_name` varchar(100) DEFAULT NULL,
  `email` varchar(100) DEFAULT NULL,
  `phone` varchar(20) NOT NULL,
  `mobile` varchar(20) DEFAULT NULL,
  `dob` date DEFAULT NULL,
  `salesRepEmployeeNumber` int(11) DEFAULT NULL,
  `creditLimit` decimal(15,2) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  `balance` decimal(12,2) NOT NULL DEFAULT 0.00,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=75 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_chartofaccounts`
--

DROP TABLE IF EXISTS `acct_chartofaccounts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_chartofaccounts` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL DEFAULT 0,
  `account_name` varchar(45) DEFAULT NULL,
  `account_number` int(11) DEFAULT NULL,
  `financial_statement` varchar(25) DEFAULT NULL,
  `account_type` varchar(25) DEFAULT NULL,
  `account_type_id` int(11) DEFAULT NULL,
  `account_subtype` varchar(45) DEFAULT NULL,
  `account_subtype_id` int(11) NOT NULL,
  `sub_account_of` int(11) NOT NULL DEFAULT 0,
  `group_account` int(11) NOT NULL DEFAULT 0,
  `start_date` date DEFAULT NULL,
  `balance` decimal(15,2) DEFAULT NULL,
  `normally` varchar(12) DEFAULT NULL,
  `generic_account` tinyint(4) NOT NULL DEFAULT 1,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_updated` datetime DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `code_index` (`account_number`)
) ENGINE=InnoDB AUTO_INCREMENT=276 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_currency`
--

DROP TABLE IF EXISTS `acct_currency`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_currency` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `country` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `currency` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `code` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `symbol` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=133 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_customerquotes`
--

DROP TABLE IF EXISTS `acct_customerquotes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_customerquotes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `quote_number` int(11) NOT NULL,
  `po_number` varchar(20) DEFAULT NULL,
  `bill_to_id` int(11) NOT NULL,
  `bill_to` text DEFAULT NULL,
  `customer_id` int(11) NOT NULL,
  `customer_name` varchar(255) NOT NULL,
  `quote_amount` decimal(15,2) NOT NULL,
  `tax` decimal(15,2) DEFAULT NULL,
  `discount` decimal(15,2) DEFAULT NULL,
  `net` decimal(15,2) NOT NULL DEFAULT 0.00,
  `due_date` date NOT NULL,
  `payment_status` enum('Unpaid','Paid') NOT NULL DEFAULT 'Unpaid',
  `quote_details` text DEFAULT NULL,
  `note` text DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` varchar(255) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `terms` varchar(12) NOT NULL DEFAULT 'onreceipt',
  `location` varchar(25) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_customers`
--

DROP TABLE IF EXISTS `acct_customers`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_customers` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL DEFAULT 0,
  `company` varchar(100) DEFAULT NULL,
  `dept` varchar(50) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `city` varchar(100) DEFAULT NULL,
  `state` varchar(30) DEFAULT NULL,
  `country` varchar(50) DEFAULT NULL,
  `zip_code` varchar(10) DEFAULT NULL,
  `website` varchar(255) DEFAULT NULL,
  `first_name` varchar(50) NOT NULL,
  `last_name` varchar(50) NOT NULL,
  `email` varchar(100) DEFAULT NULL,
  `phone` varchar(20) NOT NULL,
  `dob` date DEFAULT NULL,
  `salesRepEmployeeNumber` int(11) DEFAULT NULL,
  `creditLimit` decimal(15,2) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=17 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_expenses`
--

DROP TABLE IF EXISTS `acct_expenses`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_expenses` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL,
  `expense_type_id` int(11) NOT NULL,
  `expense_type` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `amount` decimal(15,2) NOT NULL,
  `payment_method` varchar(12) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `account_number` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_expensetypes`
--

DROP TABLE IF EXISTS `acct_expensetypes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_expensetypes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` date DEFAULT NULL,
  `account_number` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=22 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_generalledger`
--

DROP TABLE IF EXISTS `acct_generalledger`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_generalledger` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `account_number` int(11) NOT NULL,
  `account_name` varchar(100) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `debit` decimal(15,2) NOT NULL DEFAULT 0.00,
  `credit` decimal(15,2) NOT NULL DEFAULT 0.00,
  `balance` decimal(15,2) NOT NULL DEFAULT 0.00,
  `currency` int(11) DEFAULT NULL,
  `journal_id` int(11) NOT NULL,
  `company_id` int(11) NOT NULL,
  `ledger_date` date NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `updated_by` varchar(255) DEFAULT NULL,
  `updated_date` timestamp NULL DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=59 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_journalentries`
--

DROP TABLE IF EXISTS `acct_journalentries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_journalentries` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `account_name` varchar(100) DEFAULT NULL,
  `entry_date` date NOT NULL,
  `entry_description` varchar(255) NOT NULL,
  `reference` varchar(255) DEFAULT NULL,
  `account_number` int(11) NOT NULL,
  `debit` decimal(15,2) NOT NULL DEFAULT 0.00,
  `credit` decimal(15,2) NOT NULL DEFAULT 0.00,
  `currency` int(11) DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=125 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_payments`
--

DROP TABLE IF EXISTS `acct_payments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_payments` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `description` text NOT NULL,
  `customer_id` int(11) NOT NULL,
  `vendor_id` int(11) DEFAULT NULL,
  `payment_number` int(11) DEFAULT NULL,
  `payment_date` date NOT NULL,
  `payment_amount` decimal(15,2) NOT NULL,
  `payment_method` varchar(15) NOT NULL DEFAULT 'cash',
  `reference` varchar(255) DEFAULT NULL,
  `in_or_out` tinyint(4) NOT NULL,
  `invoice_number` int(11) DEFAULT NULL,
  `invoice_id` int(11) DEFAULT NULL,
  `bill_number` int(11) DEFAULT NULL,
  `bill_id` int(11) DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `payment_status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_productservicecategories`
--

DROP TABLE IF EXISTS `acct_productservicecategories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_productservicecategories` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL,
  `name` varchar(25) NOT NULL,
  `description` text DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_productservices`
--

DROP TABLE IF EXISTS `acct_productservices`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_productservices` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL,
  `name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `display_name` varchar(255) NOT NULL,
  `service_type` enum('product','service','both') NOT NULL,
  `category` int(11) DEFAULT NULL,
  `selling_price` decimal(15,2) NOT NULL,
  `purchase_price` decimal(15,2) DEFAULT NULL,
  `inventory_asset_account` int(11) NOT NULL,
  `income_account` int(11) NOT NULL,
  `expense_account` int(11) NOT NULL,
  `quantity` int(11) NOT NULL DEFAULT 1,
  `reorder_level` int(11) DEFAULT NULL,
  `SKU` varchar(20) DEFAULT NULL,
  `transaction_type` enum('sale','purchase','both') NOT NULL,
  `date_created` timestamp NULL DEFAULT current_timestamp(),
  `updated_at` timestamp NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_purchaseorders`
--

DROP TABLE IF EXISTS `acct_purchaseorders`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_purchaseorders` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `purchase_order_number` int(11) NOT NULL,
  `po_number` varchar(50) DEFAULT NULL,
  `purchase_order_from` text DEFAULT NULL,
  `vendor_id` int(11) DEFAULT NULL,
  `vendor_name` varchar(255) NOT NULL,
  `purchase_order_amount` decimal(15,2) NOT NULL,
  `tax` decimal(15,2) DEFAULT NULL,
  `discount` decimal(15,2) DEFAULT NULL,
  `net` decimal(15,2) DEFAULT NULL,
  `due_date` date NOT NULL,
  `payment_status` enum('Unpaid','Paid') NOT NULL DEFAULT 'Unpaid',
  `purchase_order_details` text DEFAULT NULL,
  `note` text DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `terms` varchar(12) NOT NULL DEFAULT 'onreceipt',
  `location` varchar(25) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_vendorestimates`
--

DROP TABLE IF EXISTS `acct_vendorestimates`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_vendorestimates` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `estimate_number` int(11) NOT NULL,
  `po_number` varchar(50) DEFAULT NULL,
  `estimate_from` text DEFAULT NULL,
  `vendor_id` int(11) DEFAULT NULL,
  `vendor_name` varchar(255) NOT NULL,
  `estimate_amount` decimal(15,2) NOT NULL,
  `tax` decimal(15,2) DEFAULT NULL,
  `discount` decimal(15,2) DEFAULT NULL,
  `net` decimal(15,2) DEFAULT NULL,
  `due_date` date NOT NULL,
  `payment_status` enum('Unpaid','Paid') NOT NULL DEFAULT 'Unpaid',
  `estimate_details` text DEFAULT NULL,
  `note` text DEFAULT NULL,
  `company_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `created_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `terms` varchar(12) NOT NULL DEFAULT 'onreceipt',
  `location` varchar(25) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `acct_vendors`
--

DROP TABLE IF EXISTS `acct_vendors`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `acct_vendors` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `company_id` int(11) NOT NULL DEFAULT 0,
  `company` varchar(100) DEFAULT NULL,
  `dept` varchar(50) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `city` varchar(100) DEFAULT NULL,
  `state` varchar(30) DEFAULT NULL,
  `country` varchar(50) DEFAULT NULL,
  `zip_code` varchar(10) DEFAULT NULL,
  `website` varchar(255) DEFAULT NULL,
  `first_name` varchar(50) NOT NULL,
  `last_name` varchar(50) NOT NULL,
  `email` varchar(100) DEFAULT NULL,
  `phone` varchar(20) NOT NULL,
  `dob` date DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `activity_log`
--

DROP TABLE IF EXISTS `activity_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `activity_log` (
  `log_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `activity_date` datetime NOT NULL,
  `user_id` int(11) NOT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `logcat` varchar(20) NOT NULL,
  `description` text NOT NULL,
  PRIMARY KEY (`log_id`),
  KEY `activity_date` (`activity_date`,`user_id`),
  KEY `logcat` (`logcat`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=1199741 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `admissions`
--

DROP TABLE IF EXISTS `admissions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `admissions` (
  `admission_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `ward` varchar(50) DEFAULT NULL,
  `bed` varchar(20) DEFAULT NULL,
  `room_type` varchar(25) DEFAULT 'ward',
  `startdate` datetime DEFAULT NULL,
  `enddate` datetime DEFAULT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `status` varchar(15) NOT NULL DEFAULT 'vacant',
  `note` text DEFAULT NULL,
  `price` decimal(15,2) NOT NULL DEFAULT 0.00,
  `action_status` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `patient_type` varchar(15) DEFAULT NULL,
  PRIMARY KEY (`admission_id`),
  KEY `ward` (`ward`,`patient_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=262 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `admissions_history`
--

DROP TABLE IF EXISTS `admissions_history`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `admissions_history` (
  `admissions_history_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(50) DEFAULT NULL,
  `phone` varchar(15) DEFAULT NULL,
  `created_at` datetime NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `date_admitted` datetime DEFAULT NULL,
  `date_discharged` datetime DEFAULT NULL,
  `note` text DEFAULT NULL,
  `doctor` int(11) DEFAULT NULL,
  `ward` varchar(50) NOT NULL,
  `bed` varchar(20) NOT NULL,
  `admission_type` varchar(30) DEFAULT NULL,
  `action` varchar(12) NOT NULL,
  `length_of_stay` varchar(25) DEFAULT NULL,
  `clinical_procedure` varchar(255) DEFAULT NULL,
  `procedure_time` varchar(15) DEFAULT NULL,
  `procedure_length` varchar(25) DEFAULT NULL,
  `anaesthetic` varchar(100) NOT NULL,
  `icu_required` tinyint(4) NOT NULL DEFAULT 0,
  `ccu_required` tinyint(4) NOT NULL DEFAULT 0,
  `other_issues` text DEFAULT NULL,
  `obese` tinyint(4) NOT NULL DEFAULT 0,
  `confused` tinyint(4) NOT NULL DEFAULT 0,
  `limited_mobility` tinyint(4) DEFAULT 0,
  PRIMARY KEY (`admissions_history_id`),
  KEY `patient_id` (`patient_id`,`created_at`,`ward`,`admission_type`),
  KEY `action` (`action`),
  KEY `patient_name` (`patient_name`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=21746 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `admissions_patients_discharge`
--

DROP TABLE IF EXISTS `admissions_patients_discharge`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `admissions_patients_discharge` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `date_discharged` datetime NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `discharge_approved_by` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `admissions_history_id` int(11) DEFAULT NULL,
  `reason` text NOT NULL,
  `diagnosis_at_internment` text DEFAULT NULL,
  `treatment_taken` text DEFAULT NULL,
  `is_future_treatment_required` tinyint(4) NOT NULL DEFAULT 0,
  `is_medications_prescribed` tinyint(4) DEFAULT NULL,
  `follow_up_note` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=1796 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `admissions_patients_transfer`
--

DROP TABLE IF EXISTS `admissions_patients_transfer`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `admissions_patients_transfer` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `admissions_history_id` int(11) DEFAULT NULL,
  `transfer_date` datetime NOT NULL,
  `transfered_by` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `reason` varchar(100) DEFAULT NULL,
  `category` varchar(30) DEFAULT NULL,
  `guardian_name` varchar(100) DEFAULT NULL,
  `guardian_phone` varchar(20) DEFAULT NULL,
  `diagnosis` text DEFAULT NULL,
  `diagnosis_code` varchar(255) DEFAULT NULL,
  `period_of_treatment` varchar(100) DEFAULT NULL,
  `vitals` text DEFAULT NULL,
  `oxygen_admin` text DEFAULT NULL,
  `medication_administered` text DEFAULT NULL,
  `iv_fluid_given` text DEFAULT NULL,
  `patient_condition` text DEFAULT NULL,
  `attending_physician` int(11) DEFAULT NULL,
  `transfer_nurse` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=794 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `agcare_services`
--

DROP TABLE IF EXISTS `agcare_services`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `agcare_services` (
  `item_id` varchar(5) DEFAULT NULL,
  `   NAME` varchar(96) DEFAULT NULL,
  `CATEGORY` varchar(8) DEFAULT NULL,
  `sub_category_name` varchar(23) DEFAULT NULL,
  `summary_bill_category` varchar(23) DEFAULT NULL,
  `id` int(11) NOT NULL AUTO_INCREMENT,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=843 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `ai_image_analysis`
--

DROP TABLE IF EXISTS `ai_image_analysis`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `ai_image_analysis` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `pid` varchar(50) NOT NULL COMMENT 'Patient ID',
  `filename` varchar(255) NOT NULL COMMENT 'Image filename',
  `analysis` longtext NOT NULL COMMENT 'AI analysis results',
  `facility_id` int(11) NOT NULL COMMENT 'Facility ID',
  `created_by` int(11) NOT NULL COMMENT 'User ID who created the analysis',
  `created_at` datetime NOT NULL DEFAULT current_timestamp() COMMENT 'Analysis creation timestamp',
  PRIMARY KEY (`id`),
  KEY `idx_pid` (`pid`),
  KEY `idx_filename` (`filename`),
  KEY `idx_facility_id` (`facility_id`),
  KEY `idx_created_at` (`created_at`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_unicode_ci COMMENT='AI Image Analysis Results';
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_appointment_schedules`
--

DROP TABLE IF EXISTS `antenatal_appointment_schedules`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_appointment_schedules` (
  `schedule_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `schedule_ref` varchar(100) NOT NULL,
  `appointment_type_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `schedule_date` date NOT NULL,
  `schedule_time` time NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `date_done` datetime NOT NULL,
  `note` text NOT NULL,
  PRIMARY KEY (`schedule_id`),
  KEY `patient_id` (`patient_id`,`schedule_date`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=253 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_appointment_types`
--

DROP TABLE IF EXISTS `antenatal_appointment_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_appointment_types` (
  `appointment_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(100) NOT NULL,
  `description` text NOT NULL,
  `time_in_weeks` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`appointment_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=15 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_attendances`
--

DROP TABLE IF EXISTS `antenatal_attendances`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_attendances` (
  `attendance_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `note` text NOT NULL,
  `recommendations` text NOT NULL,
  PRIMARY KEY (`attendance_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_caesarean_section`
--

DROP TABLE IF EXISTS `antenatal_caesarean_section`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_caesarean_section` (
  `csection_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `remark` text DEFAULT NULL,
  PRIMARY KEY (`csection_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_induction_stimulation_labour`
--

DROP TABLE IF EXISTS `antenatal_induction_stimulation_labour`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_induction_stimulation_labour` (
  `islabour_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` int(11) NOT NULL,
  `staff_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `parity` varchar(10) NOT NULL,
  `gravida` varchar(10) NOT NULL,
  `maturity` varchar(10) NOT NULL,
  `time_of_induction` varchar(10) NOT NULL,
  `medical` varchar(50) NOT NULL,
  `stimulation` varchar(25) NOT NULL,
  `surgical` varchar(25) NOT NULL,
  `surgical_induction` varchar(25) NOT NULL,
  `oxytoxic_infusion` varchar(25) NOT NULL,
  `presentation` varchar(10) NOT NULL,
  `cephalic_breech` varchar(10) NOT NULL,
  `frank_complete` varchar(10) NOT NULL,
  `station` varchar(25) NOT NULL,
  `position` varchar(25) NOT NULL,
  `cervix` text NOT NULL,
  `membranes_swept` varchar(25) NOT NULL,
  `pom` varchar(10) NOT NULL,
  `liquor` varchar(10) NOT NULL,
  `other_remarks` text NOT NULL,
  `delivery_type` varchar(25) NOT NULL,
  `induction_delivery` varchar(10) NOT NULL,
  `interval` varchar(7) NOT NULL,
  `remarks` text NOT NULL,
  `oxytoxic_infusion2` varchar(25) NOT NULL,
  `units` varchar(7) NOT NULL,
  `litreof` varchar(30) NOT NULL,
  `infusion` varchar(30) NOT NULL,
  PRIMARY KEY (`islabour_id`),
  KEY `user_id` (`user_id`,`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_induction_stimulation_labour_log`
--

DROP TABLE IF EXISTS `antenatal_induction_stimulation_labour_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_induction_stimulation_labour_log` (
  `islabour_log_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` int(11) NOT NULL,
  `staff_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `rate_drops_min` decimal(8,2) NOT NULL,
  `length_contractions_secs` decimal(8,2) NOT NULL,
  `type_of_contraction` varchar(40) NOT NULL,
  `fhrate` varchar(7) NOT NULL,
  `maternal_pulse` varchar(7) NOT NULL,
  `maternal_bp` varchar(7) NOT NULL,
  `analgesics_other_remarks` text NOT NULL,
  PRIMARY KEY (`islabour_log_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_initial_consultations`
--

DROP TABLE IF EXISTS `antenatal_initial_consultations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_initial_consultations` (
  `consultation_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `previous_illness` varchar(10) DEFAULT NULL,
  `previous_pregnancies` int(11) DEFAULT NULL,
  `para` varchar(5) DEFAULT NULL,
  `gravida` varchar(5) DEFAULT NULL,
  `alive` int(11) DEFAULT NULL,
  `previous_obstetric_complications` varchar(7) DEFAULT NULL,
  `previous_contracted` varchar(7) DEFAULT NULL,
  `menarche` varchar(7) DEFAULT NULL,
  `menstrual_circle` varchar(7) DEFAULT NULL,
  `lmp` varchar(15) DEFAULT NULL,
  `edd` varchar(15) DEFAULT NULL,
  `date_of_first_movements` datetime DEFAULT NULL,
  `first_exam_date` datetime DEFAULT NULL,
  `first_exam_bp` int(10) DEFAULT NULL,
  `fe_bp` varchar(10) DEFAULT NULL,
  `fe_urine` varchar(7) DEFAULT NULL,
  `fe_sugar` varchar(7) DEFAULT NULL,
  `fe_alb` varchar(7) DEFAULT NULL,
  `fe_wr` varchar(7) DEFAULT NULL,
  `fe_height` varchar(7) DEFAULT NULL,
  `fe_weight` varchar(7) DEFAULT NULL,
  `height_of_fungus` varchar(7) DEFAULT NULL,
  `position` varchar(10) DEFAULT NULL,
  `engaged` varchar(15) DEFAULT NULL,
  `oedema` varchar(10) DEFAULT NULL,
  `breasts` varchar(10) DEFAULT NULL,
  `goitre` varchar(10) DEFAULT NULL,
  `teeth` varchar(10) DEFAULT NULL,
  `nutrition` varchar(20) DEFAULT NULL,
  `anaesia` varchar(15) DEFAULT NULL,
  `cvs` varchar(15) DEFAULT NULL,
  `resps` varchar(10) DEFAULT NULL,
  `treatment_and_comments` text DEFAULT NULL,
  `next_visit_date` datetime DEFAULT NULL,
  `number_of_weeks` varchar(10) DEFAULT NULL,
  `family_n_socialhx` text DEFAULT NULL,
  `recommendation_for_delivery` text DEFAULT NULL,
  `pelvic_estimation` varchar(20) DEFAULT NULL,
  PRIMARY KEY (`consultation_id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_midwife_examination`
--

DROP TABLE IF EXISTS `antenatal_midwife_examination`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_midwife_examination` (
  `midwife_exam_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` int(11) NOT NULL,
  `staff_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `contractors` tinyint(4) NOT NULL,
  `contractors_duration` decimal(10,2) NOT NULL,
  `membranes_ruptured` tinyint(4) NOT NULL,
  `membranes_ruptured_duration` decimal(10,2) NOT NULL,
  `show` tinyint(4) NOT NULL,
  `no_labour_notes` int(11) NOT NULL,
  `lmp` varchar(20) NOT NULL,
  `edd` varchar(20) NOT NULL,
  `gestation_period` int(11) NOT NULL,
  `other_history` text NOT NULL,
  `temperature` int(11) NOT NULL,
  `pulse` int(11) NOT NULL,
  `bp` int(11) NOT NULL,
  `oedema` tinyint(4) NOT NULL,
  `urine` varchar(20) NOT NULL,
  `ordinary_specimen` varchar(50) NOT NULL,
  `gsu` varchar(50) NOT NULL,
  `albumen` int(11) NOT NULL,
  `sugar` int(11) NOT NULL,
  `ketones` int(11) NOT NULL,
  `pondal_height_maturity` int(11) NOT NULL,
  `phm_weeks` int(11) NOT NULL,
  `presentation` int(11) NOT NULL,
  `position` int(11) NOT NULL,
  `engagement` int(11) NOT NULL,
  `fhrate` int(11) NOT NULL,
  `reg_irreg` int(11) NOT NULL,
  `contractions_strength` int(11) NOT NULL,
  `interval` int(11) NOT NULL,
  `mins_duration` int(11) NOT NULL,
  `so_observations` text NOT NULL,
  `so_instructions` text NOT NULL,
  PRIMARY KEY (`midwife_exam_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_patients_quickdata`
--

DROP TABLE IF EXISTS `antenatal_patients_quickdata`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_patients_quickdata` (
  `quickdata_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `gravida` varchar(50) NOT NULL,
  `parity` varchar(50) NOT NULL,
  `last_menstrual_period` date NOT NULL,
  `last_child_birth` varchar(100) DEFAULT NULL,
  `date_of_booking` date NOT NULL,
  `duration_at_booking` varchar(100) NOT NULL,
  `previous_pregnancies` text DEFAULT NULL,
  `no_of_living_children` tinyint(4) NOT NULL,
  `previous_history` text DEFAULT NULL,
  `age_at_marriage` varchar(10) DEFAULT NULL,
  `edd` varchar(20) DEFAULT NULL,
  `gestational_age` int(11) NOT NULL DEFAULT 0,
  `hepatitisb` varchar(20) DEFAULT NULL,
  `hepatitisc` varchar(20) DEFAULT NULL,
  `vdrl` varchar(20) DEFAULT NULL,
  `hiv` varchar(20) DEFAULT NULL,
  `urinary_symptons` varchar(1) DEFAULT NULL,
  `swelling_of_ankles` varchar(1) DEFAULT NULL,
  `vomitting` varchar(1) DEFAULT NULL,
  `bleeding` varchar(1) DEFAULT NULL,
  `discharge` varchar(1) DEFAULT NULL,
  `other_symptons` varchar(255) DEFAULT NULL,
  `general_condition` text DEFAULT NULL,
  `oedema` varchar(50) DEFAULT NULL,
  `anaemia` varchar(50) DEFAULT NULL,
  `respiratory_system` text DEFAULT NULL,
  `cardiovascular_system` text DEFAULT NULL,
  `abdomen` varchar(50) DEFAULT NULL,
  `spleen` varchar(50) DEFAULT NULL,
  `liver` varchar(50) DEFAULT NULL,
  `preliminary_pelvic_assessment` varchar(100) DEFAULT NULL,
  `height` varchar(10) DEFAULT NULL,
  `weight` varchar(10) DEFAULT NULL,
  `bp` varchar(10) DEFAULT NULL,
  `urine_albumin` varchar(50) DEFAULT NULL,
  `sugar` varchar(20) DEFAULT NULL,
  `breast_and_niples` varchar(20) DEFAULT NULL,
  `hb` varchar(20) DEFAULT NULL,
  `genotype` varchar(10) DEFAULT NULL,
  `kahn` varchar(20) DEFAULT NULL,
  `blood_group` varchar(10) DEFAULT NULL,
  `rb` varchar(10) DEFAULT NULL,
  `chest_xray` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`quickdata_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3212 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_patients_quickdata_backup`
--

DROP TABLE IF EXISTS `antenatal_patients_quickdata_backup`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_patients_quickdata_backup` (
  `quickdata_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `gravida` varchar(50) NOT NULL,
  `parity` varchar(50) NOT NULL,
  `last_menstrual_period` date NOT NULL,
  `last_child_birth` varchar(100) DEFAULT NULL,
  `date_of_booking` date NOT NULL,
  `duration_at_booking` varchar(100) NOT NULL,
  `previous_pregnancies` text DEFAULT NULL,
  `no_of_living_children` tinyint(4) NOT NULL,
  `previous_history` text DEFAULT NULL,
  `age_at_marriage` varchar(10) DEFAULT NULL,
  `edd` varchar(20) DEFAULT NULL,
  `gestational_age` int(11) NOT NULL DEFAULT 0,
  `hepatitisb` varchar(20) DEFAULT NULL,
  `hepatitisc` varchar(20) DEFAULT NULL,
  `vdrl` varchar(20) DEFAULT NULL,
  `hiv` varchar(20) DEFAULT NULL,
  `urinary_symptons` varchar(1) DEFAULT NULL,
  `swelling_of_ankles` varchar(1) DEFAULT NULL,
  `vomitting` varchar(1) DEFAULT NULL,
  `bleeding` varchar(1) DEFAULT NULL,
  `discharge` varchar(1) DEFAULT NULL,
  `other_symptons` varchar(255) DEFAULT NULL,
  `general_condition` text DEFAULT NULL,
  `oedema` varchar(50) DEFAULT NULL,
  `anaemia` varchar(50) DEFAULT NULL,
  `respiratory_system` text DEFAULT NULL,
  `cardiovascular_system` text DEFAULT NULL,
  `abdomen` varchar(50) DEFAULT NULL,
  `spleen` varchar(50) DEFAULT NULL,
  `liver` varchar(50) DEFAULT NULL,
  `preliminary_pelvic_assessment` varchar(100) DEFAULT NULL,
  `height` varchar(10) DEFAULT NULL,
  `weight` varchar(10) DEFAULT NULL,
  `bp` varchar(10) DEFAULT NULL,
  `urine_albumin` varchar(50) DEFAULT NULL,
  `sugar` varchar(20) DEFAULT NULL,
  `breast_and_niples` varchar(20) DEFAULT NULL,
  `hb` varchar(20) DEFAULT NULL,
  `genotype` varchar(10) DEFAULT NULL,
  `kahn` varchar(20) DEFAULT NULL,
  `blood_group` varchar(10) DEFAULT NULL,
  `rb` varchar(10) DEFAULT NULL,
  `chest_xray` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`quickdata_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=144 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_patients_quickdata_old`
--

DROP TABLE IF EXISTS `antenatal_patients_quickdata_old`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_patients_quickdata_old` (
  `quickdata_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `gravida` varchar(50) NOT NULL,
  `parity` varchar(50) NOT NULL,
  `last_menstrual_period` varchar(50) NOT NULL,
  `last_child_birth` varchar(100) DEFAULT NULL,
  `date_of_booking` date NOT NULL,
  `duration_at_booking` varchar(100) NOT NULL,
  `previous_pregnancies` text DEFAULT NULL,
  `no_of_living_children` tinyint(4) NOT NULL,
  `previous_history` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`quickdata_id`),
  KEY `patient_id` (`patient_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_previous_pregnancies`
--

DROP TABLE IF EXISTS `antenatal_previous_pregnancies`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_previous_pregnancies` (
  `pregnancy_id` int(11) NOT NULL AUTO_INCREMENT,
  `patient_id` int(11) NOT NULL,
  `date_of_birth` date NOT NULL,
  `duration_of_pregnancy` varchar(12) NOT NULL,
  `birth_weight` decimal(6,2) NOT NULL DEFAULT 0.00,
  `complications` varchar(255) NOT NULL,
  `puerperium` varchar(255) NOT NULL,
  `age_of_death` varchar(100) NOT NULL,
  `cause_of_death` varchar(255) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`pregnancy_id`)
) ENGINE=InnoDB AUTO_INCREMENT=207 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_puerperiums`
--

DROP TABLE IF EXISTS `antenatal_puerperiums`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_puerperiums` (
  `puerperium_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `note` text NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `img_url` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`puerperium_id`),
  KEY `user_id` (`user_id`,`date_created`),
  KEY `patient_id` (`patient_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_surgeon_examination`
--

DROP TABLE IF EXISTS `antenatal_surgeon_examination`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_surgeon_examination` (
  `surgeon_exam_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` int(11) NOT NULL,
  `date_modified` int(11) NOT NULL,
  `relevant_history` text DEFAULT NULL,
  `general_condition` text DEFAULT NULL,
  `cvs` varchar(50) DEFAULT NULL,
  `bp` varchar(10) DEFAULT NULL,
  `hb` varchar(10) DEFAULT NULL,
  `rs` varchar(50) DEFAULT NULL,
  `abdomen` varchar(50) DEFAULT NULL,
  `scar` tinyint(4) DEFAULT NULL,
  `tender` tinyint(4) DEFAULT NULL,
  `obstetrical_maturity` varchar(25) DEFAULT NULL,
  `presentation` varchar(30) DEFAULT NULL,
  `position` varchar(30) DEFAULT NULL,
  `portion_above_brim` varchar(30) DEFAULT NULL,
  `contractions` tinyint(4) DEFAULT NULL,
  `contractions_detail` text DEFAULT NULL,
  `overlap` set('NIL','SLIGHT','MODERATE','GROSS') DEFAULT NULL,
  `ewf` varchar(20) DEFAULT NULL,
  `fh` varchar(20) DEFAULT NULL,
  `regular_specify` varchar(20) DEFAULT NULL,
  `vulva_and_vagina` int(11) DEFAULT NULL,
  `cervix_effacement` varchar(20) DEFAULT NULL,
  `dilation` varchar(20) DEFAULT NULL,
  `membranes` varchar(20) DEFAULT NULL,
  `application_to_pp` varchar(20) DEFAULT NULL,
  `level_presenting_part` varchar(20) DEFAULT NULL,
  `degree_of_caput` varchar(20) DEFAULT NULL,
  `degree_of_moulding` varchar(20) DEFAULT NULL,
  `position_of_fotus` varchar(20) DEFAULT NULL,
  `liquor` varchar(20) DEFAULT NULL,
  `meconium` varchar(20) DEFAULT NULL,
  `cord` varchar(20) DEFAULT NULL,
  `shade_of_inlet` varchar(20) DEFAULT NULL,
  `angle_of_inclinition` varchar(20) DEFAULT NULL,
  `consugate_diag` varchar(20) DEFAULT NULL,
  `tranverse_of_brim` varchar(20) DEFAULT NULL,
  `ap_mid_cavity` varchar(20) DEFAULT NULL,
  `bi_spinous_ligament` varchar(20) DEFAULT NULL,
  `ischial_spines` varchar(20) DEFAULT NULL,
  `sacruo_phenous` varchar(20) DEFAULT NULL,
  `sacrum` varchar(20) DEFAULT NULL,
  `coccyx` varchar(20) DEFAULT NULL,
  `apo` varchar(20) DEFAULT NULL,
  `sidewells_of_pervis` varchar(20) DEFAULT NULL,
  `intertuserous_diameter` varchar(20) DEFAULT NULL,
  `angleofarch_characterofram` varchar(20) DEFAULT NULL,
  `estimate_of_capacity` varchar(20) DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_virgina_delivery`
--

DROP TABLE IF EXISTS `antenatal_virgina_delivery`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_virgina_delivery` (
  `delivery_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `remarks` text DEFAULT NULL,
  `practitioner_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`delivery_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `antenatal_vital_signs`
--

DROP TABLE IF EXISTS `antenatal_vital_signs`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `antenatal_vital_signs` (
  `vitals_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` int(11) DEFAULT NULL,
  `height_of_fundus` varchar(15) NOT NULL,
  `presentation_n_position` varchar(255) NOT NULL,
  `part_to_brim` varchar(20) NOT NULL,
  `foetal_heart` varchar(30) NOT NULL,
  `urine` varchar(20) DEFAULT NULL,
  `bp` varchar(10) DEFAULT NULL,
  `weight` decimal(7,2) NOT NULL DEFAULT 0.00,
  `oedema` varchar(1) NOT NULL,
  `note` text DEFAULT NULL,
  `return_date` date NOT NULL,
  PRIMARY KEY (`vitals_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=16192 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `appointments`
--

DROP TABLE IF EXISTS `appointments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `appointments` (
  `appointment_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `appointment_type` varchar(30) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `phone` varchar(15) DEFAULT NULL,
  `user_id` int(11) NOT NULL,
  `title` varchar(100) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `symptoms` text DEFAULT NULL,
  `doctor` int(30) DEFAULT 0,
  `appdate` datetime NOT NULL,
  `timeslot_id` tinyint(4) NOT NULL,
  `starttime_timestamp` varchar(20) DEFAULT NULL,
  `booking_timezone` varchar(50) DEFAULT NULL,
  `app_starttime` time DEFAULT NULL,
  `app_endtime` time DEFAULT NULL,
  `duration` decimal(10,2) NOT NULL DEFAULT 15.00,
  `enddate` datetime DEFAULT NULL,
  `frequency_id` int(11) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `status` varchar(40) NOT NULL DEFAULT 'pending',
  `time_used` int(11) DEFAULT 0,
  `cancel_reason` text DEFAULT NULL,
  `reschedule_reason` text DEFAULT NULL,
  `upload_status` tinyint(4) NOT NULL DEFAULT 0,
  `telemed_status` varchar(10) NOT NULL DEFAULT 'pending',
  `enable_telemed` varchar(1) DEFAULT NULL,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `payment_status` varchar(10) NOT NULL DEFAULT 'unpaid',
  PRIMARY KEY (`appointment_id`),
  KEY `patient_id` (`patient_id`,`doctor`,`appdate`,`status`),
  KEY `appointment_type` (`appointment_type`),
  KEY `facility_id` (`facility_id`),
  KEY `timeslot_id` (`timeslot_id`)
) ENGINE=InnoDB AUTO_INCREMENT=1270 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `appointments_old`
--

DROP TABLE IF EXISTS `appointments_old`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `appointments_old` (
  `appointment_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `appointment_type` varchar(30) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `title` varchar(100) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `symptoms` text DEFAULT NULL,
  `doctor` int(30) DEFAULT 0,
  `appdate` datetime NOT NULL,
  `timeslot_id` tinyint(4) NOT NULL,
  `starttime_timestamp` varchar(20) DEFAULT NULL,
  `booking_timezone` varchar(50) DEFAULT NULL,
  `apptime` time DEFAULT NULL,
  `duration` decimal(10,2) NOT NULL DEFAULT 1.00,
  `enddate` datetime DEFAULT NULL,
  `frequency_id` int(11) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `status` varchar(40) NOT NULL DEFAULT 'pending',
  `time_used` int(11) DEFAULT 0,
  `cancel_reason` text DEFAULT NULL,
  `reschedule_reason` text DEFAULT NULL,
  `upload_status` tinyint(4) NOT NULL DEFAULT 0,
  `telemed_status` varchar(10) NOT NULL DEFAULT 'pending',
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `payment_status` varchar(10) NOT NULL DEFAULT 'unpaid',
  PRIMARY KEY (`appointment_id`),
  KEY `patient_id` (`patient_id`,`doctor`,`appdate`,`status`),
  KEY `appointment_type` (`appointment_type`),
  KEY `facility_id` (`facility_id`),
  KEY `timeslot_id` (`timeslot_id`)
) ENGINE=InnoDB AUTO_INCREMENT=105 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `banks`
--

DROP TABLE IF EXISTS `banks`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `banks` (
  `bank_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(100) NOT NULL,
  `address` varchar(100) NOT NULL,
  `account_manager` varchar(50) NOT NULL,
  `account_manager_phone` varchar(16) NOT NULL,
  `account_manager_email` int(50) DEFAULT NULL,
  `current_balance` decimal(15,2) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'active',
  PRIMARY KEY (`bank_id`),
  UNIQUE KEY `name` (`name`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `births`
--

DROP TABLE IF EXISTS `births`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `births` (
  `birth_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `parent_id` int(11) NOT NULL,
  `dob` datetime NOT NULL,
  `weight` varchar(5) NOT NULL,
  `height` varchar(5) NOT NULL,
  `baby_names` varchar(255) NOT NULL,
  `sex` varchar(10) NOT NULL DEFAULT 'Male',
  `user_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `staff_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL ON UPDATE current_timestamp(),
  `note` text NOT NULL,
  PRIMARY KEY (`birth_id`),
  KEY `dob` (`dob`,`parent_id`),
  KEY `sex` (`sex`),
  KEY `patient_id` (`patient_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=61 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `cashier_till`
--

DROP TABLE IF EXISTS `cashier_till`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `cashier_till` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `cashier_id` int(11) NOT NULL,
  `till_date` datetime NOT NULL DEFAULT current_timestamp(),
  `till_type` tinyint(4) NOT NULL,
  `customer_id` int(11) DEFAULT NULL,
  `customer_name` varchar(100) DEFAULT NULL,
  `amount` decimal(15,2) NOT NULL,
  `balance` decimal(15,2) NOT NULL,
  `payment_type` varchar(12) NOT NULL,
  `note` text DEFAULT NULL,
  `date_modified` datetime DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=823 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `chart_of_accounts`
--

DROP TABLE IF EXISTS `chart_of_accounts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `chart_of_accounts` (
  `chart_of_accounts_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `account_name` varchar(45) DEFAULT NULL,
  `code` int(11) NOT NULL,
  `financial_statement` varchar(25) DEFAULT NULL,
  `group` varchar(25) DEFAULT NULL,
  `sub_group` varchar(45) DEFAULT NULL,
  `normally` varchar(12) DEFAULT NULL,
  `generic_account` tinyint(11) NOT NULL DEFAULT 1,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_updated` datetime DEFAULT NULL,
  PRIMARY KEY (`chart_of_accounts_id`),
  KEY `code_index` (`code`)
) ENGINE=InnoDB AUTO_INCREMENT=116 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `chest_pain_entries`
--

DROP TABLE IF EXISTS `chest_pain_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `chest_pain_entries` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `category` varchar(100) NOT NULL,
  `option` varchar(255) NOT NULL,
  `entry_on` varchar(3) DEFAULT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=42 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `chief_complaints`
--

DROP TABLE IF EXISTS `chief_complaints`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `chief_complaints` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `complaint` varchar(255) NOT NULL,
  `department` varchar(255) NOT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  KEY `complaint` (`complaint`)
) ENGINE=InnoDB AUTO_INCREMENT=60 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `ci_sessions`
--

DROP TABLE IF EXISTS `ci_sessions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `ci_sessions` (
  `id` varchar(40) NOT NULL,
  `ip_address` varchar(45) NOT NULL,
  `timestamp` int(10) unsigned NOT NULL DEFAULT 0,
  `data` blob NOT NULL,
  PRIMARY KEY (`id`),
  KEY `ci_sessions_timestamp` (`timestamp`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `comments`
--

DROP TABLE IF EXISTS `comments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `comments` (
  `comment_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` varchar(20) NOT NULL,
  `post_id` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  `image_url` varchar(150) DEFAULT NULL,
  `media_url` varchar(150) DEFAULT NULL,
  `videocode` text DEFAULT NULL,
  `date_created` timestamp NULL DEFAULT current_timestamp(),
  `status` tinyint(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`comment_id`),
  KEY `post_id` (`post_id`)
) ENGINE=InnoDB AUTO_INCREMENT=60 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `complaints`
--

DROP TABLE IF EXISTS `complaints`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `complaints` (
  `complaint` varchar(255) NOT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`complaint`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `config`
--

DROP TABLE IF EXISTS `config`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `config` (
  `key` varchar(255) NOT NULL,
  `value` text NOT NULL,
  PRIMARY KEY (`key`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `consultations`
--

DROP TABLE IF EXISTS `consultations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `consultations` (
  `consultation_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `consultation_type` varchar(25) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `images` text DEFAULT NULL,
  `doctor` int(30) DEFAULT 0,
  `trans_date` datetime NOT NULL,
  `notes_location` varchar(1) NOT NULL DEFAULT 'c',
  PRIMARY KEY (`consultation_id`),
  KEY `patient_id` (`patient_id`,`doctor`,`trans_date`),
  KEY `appointment_type` (`consultation_type`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=78006 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_contact_notes`
--

DROP TABLE IF EXISTS `crm_contact_notes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_contact_notes` (
  `note_id` int(11) NOT NULL AUTO_INCREMENT,
  `title` varchar(255) DEFAULT NULL,
  `note` text NOT NULL,
  `created_by` int(11) NOT NULL,
  `customer_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`note_id`),
  KEY `note` (`title`)
) ENGINE=InnoDB AUTO_INCREMENT=16 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_customer_broadcasts`
--

DROP TABLE IF EXISTS `crm_customer_broadcasts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_customer_broadcasts` (
  `queue_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `message_type` varchar(15) NOT NULL,
  `message` tinytext DEFAULT NULL,
  `destination_group` varchar(12) DEFAULT NULL,
  `hmo_id` tinyint(4) DEFAULT NULL,
  `start_send` datetime DEFAULT NULL,
  `date_queued` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `message_medium` char(1) DEFAULT NULL,
  PRIMARY KEY (`queue_id`)
) ENGINE=InnoDB AUTO_INCREMENT=17 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_mailing_list`
--

DROP TABLE IF EXISTS `crm_mailing_list`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_mailing_list` (
  `list_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `customer_type` varchar(10) DEFAULT 'corporate',
  `first_name` varchar(50) NOT NULL,
  `last_name` varchar(50) NOT NULL,
  `phone` varchar(100) DEFAULT NULL,
  `email` varchar(255) NOT NULL,
  `twitter` varchar(30) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `mail_count` int(11) NOT NULL DEFAULT 0,
  `sms_count` int(11) NOT NULL DEFAULT 0,
  `note` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `mailing_status` tinyint(4) NOT NULL DEFAULT 1,
  `last_mail_date` datetime DEFAULT NULL,
  PRIMARY KEY (`list_id`),
  UNIQUE KEY `email` (`email`),
  KEY `first_name` (`first_name`)
) ENGINE=InnoDB AUTO_INCREMENT=245 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_mailing_list_copy`
--

DROP TABLE IF EXISTS `crm_mailing_list_copy`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_mailing_list_copy` (
  `first_name` varchar(50) NOT NULL,
  `last_name` varchar(50) NOT NULL,
  `phone` varchar(100) DEFAULT NULL,
  `email` varchar(255) NOT NULL,
  UNIQUE KEY `email` (`email`),
  KEY `first_name` (`first_name`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_mailing_list_old`
--

DROP TABLE IF EXISTS `crm_mailing_list_old`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_mailing_list_old` (
  `list_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `first_name` varchar(50) NOT NULL,
  `last_name` varchar(50) NOT NULL,
  `phone` varchar(100) DEFAULT NULL,
  `email` varchar(255) NOT NULL,
  `twitter` varchar(30) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `mail_count` int(11) NOT NULL DEFAULT 0,
  `sms_count` int(11) NOT NULL DEFAULT 0,
  `note` text DEFAULT NULL,
  `mailing_status` tinyint(4) NOT NULL DEFAULT 1,
  `last_mail_date` datetime DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  PRIMARY KEY (`list_id`),
  UNIQUE KEY `email` (`email`),
  KEY `first_name` (`first_name`)
) ENGINE=InnoDB AUTO_INCREMENT=58 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_message_log`
--

DROP TABLE IF EXISTS `crm_message_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_message_log` (
  `log_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `phone` varchar(15) DEFAULT NULL,
  `email` varchar(50) DEFAULT NULL,
  `message_id` int(11) DEFAULT NULL,
  `message_type` varchar(15) NOT NULL,
  `message_medium` char(1) NOT NULL DEFAULT 's',
  `date_sent` datetime NOT NULL DEFAULT current_timestamp(),
  `message` varchar(255) DEFAULT NULL,
  `units` decimal(4,2) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`log_id`)
) ENGINE=InnoDB AUTO_INCREMENT=14731 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_newsletters`
--

DROP TABLE IF EXISTS `crm_newsletters`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_newsletters` (
  `newsletter_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `title` varchar(255) DEFAULT NULL,
  `message` text DEFAULT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `recipients` text DEFAULT NULL,
  `contact_list_touse` varchar(10) DEFAULT NULL,
  `ready_for_send` varchar(1) NOT NULL DEFAULT 'Y',
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`newsletter_id`)
) ENGINE=InnoDB AUTO_INCREMENT=71 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_newsletters_sendlog`
--

DROP TABLE IF EXISTS `crm_newsletters_sendlog`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_newsletters_sendlog` (
  `sendlog_id` int(11) NOT NULL AUTO_INCREMENT,
  `newsletter_id` int(11) NOT NULL,
  `send_option` tinyint(4) NOT NULL,
  `sent_date` datetime NOT NULL DEFAULT current_timestamp(),
  `sent_by` int(11) NOT NULL,
  PRIMARY KEY (`sendlog_id`),
  KEY `newsletter_id` (`newsletter_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `crm_queued_messages`
--

DROP TABLE IF EXISTS `crm_queued_messages`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `crm_queued_messages` (
  `queue_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `customer_id` int(11) DEFAULT NULL,
  `message_type` varchar(15) NOT NULL,
  `message` tinytext DEFAULT NULL,
  `destination_group` varchar(12) DEFAULT NULL,
  `hmo_id` tinyint(4) DEFAULT NULL,
  `phone` varchar(20) DEFAULT NULL,
  `email` varchar(100) DEFAULT NULL,
  `start_send` datetime DEFAULT NULL,
  `date_queued` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `message_medium` char(1) DEFAULT NULL,
  PRIMARY KEY (`queue_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3152 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `currency`
--

DROP TABLE IF EXISTS `currency`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `currency` (
  `currency_id` int(11) NOT NULL AUTO_INCREMENT,
  `country` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `currency` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `code` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `symbol` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  PRIMARY KEY (`currency_id`)
) ENGINE=InnoDB AUTO_INCREMENT=133 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `deaths`
--

DROP TABLE IF EXISTS `deaths`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `deaths` (
  `death_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `user_id` int(11) NOT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `sex` varchar(10) NOT NULL DEFAULT 'Male',
  `dod` datetime NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `cause` varchar(30) NOT NULL,
  `note` text NOT NULL,
  PRIMARY KEY (`death_id`),
  KEY `dod` (`dod`,`cause`),
  KEY `patient_id` (`patient_id`),
  KEY `sex` (`sex`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_ctscan`
--

DROP TABLE IF EXISTS `diag_ctscan`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_ctscan` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime NOT NULL,
  `clinical_history` text DEFAULT NULL,
  `technique` text DEFAULT NULL,
  `comments` text DEFAULT NULL,
  `abdomen` text DEFAULT NULL,
  `pelvic` text DEFAULT NULL,
  `pelvis` text DEFAULT NULL,
  `notes` text DEFAULT NULL,
  `impression` text DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_dermatology`
--

DROP TABLE IF EXISTS `diag_dermatology`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_dermatology` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime DEFAULT NULL,
  `complaint` text DEFAULT NULL,
  `dermatological_symptoms` text DEFAULT NULL,
  `site` text DEFAULT NULL,
  `onset` text DEFAULT NULL,
  `characteristics` text DEFAULT NULL,
  `radiation` text DEFAULT NULL,
  `associated_symptoms` text DEFAULT NULL,
  `time_course` text DEFAULT NULL,
  `exacerbating_or_relieving_factors` text DEFAULT NULL,
  `severity` text DEFAULT NULL,
  `previous_treatments` text DEFAULT NULL,
  `previous_episodes` text DEFAULT NULL,
  `contact_history` text DEFAULT NULL,
  `ideas` text DEFAULT NULL,
  `concerns` text DEFAULT NULL,
  `expectations` text DEFAULT NULL,
  `summary` text DEFAULT NULL,
  `signposting` text DEFAULT NULL,
  `systemic_enquiry` text DEFAULT NULL,
  `travel_history` text DEFAULT NULL,
  `sun_exposure` text DEFAULT NULL,
  `allergies` text DEFAULT NULL,
  `family_history` text DEFAULT NULL,
  `social_history` text DEFAULT NULL,
  `smoking` text DEFAULT NULL,
  `alcohol` text DEFAULT NULL,
  `recreational_drug_use` text DEFAULT NULL,
  `diet` text DEFAULT NULL,
  `occupation` text DEFAULT NULL,
  `notes` text DEFAULT NULL,
  `impression` text DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_ecg`
--

DROP TABLE IF EXISTS `diag_ecg`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_ecg` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime NOT NULL,
  `indication_for_ECG` varchar(100) DEFAULT NULL,
  `rate` varchar(50) DEFAULT NULL,
  `rhythm` varchar(50) DEFAULT NULL,
  `axis` varchar(50) DEFAULT NULL,
  `P_waves` varchar(50) DEFAULT NULL,
  `PR_interval` varchar(50) DEFAULT NULL,
  `QRS_complex` varchar(50) DEFAULT NULL,
  `QT_interval` varchar(50) DEFAULT NULL,
  `ST_segment` varchar(100) DEFAULT NULL,
  `T_waves` varchar(100) DEFAULT NULL,
  `impression` varchar(255) DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=291 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_gastro`
--

DROP TABLE IF EXISTS `diag_gastro`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_gastro` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime NOT NULL,
  `clinical_history` varchar(255) DEFAULT NULL,
  `specimen` varchar(255) DEFAULT NULL,
  `diagnosis` text DEFAULT NULL,
  `gross_description` text DEFAULT NULL,
  `microscopic_description` text DEFAULT NULL,
  `comment` text DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_mri`
--

DROP TABLE IF EXISTS `diag_mri`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_mri` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime NOT NULL,
  `indication` varchar(255) DEFAULT NULL,
  `comparison` varchar(255) DEFAULT NULL,
  `technique` text DEFAULT NULL,
  `findings` text DEFAULT NULL,
  `impression` text DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_ultrasound`
--

DROP TABLE IF EXISTS `diag_ultrasound`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_ultrasound` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime NOT NULL,
  `indication_for_Ultrasound` varchar(100) DEFAULT NULL,
  `liver` varchar(100) DEFAULT NULL,
  `gall_bladder` varchar(100) DEFAULT NULL,
  `biliary_tree` varchar(100) DEFAULT NULL,
  `pancreas` varchar(100) DEFAULT NULL,
  `right_kidney` varchar(100) DEFAULT NULL,
  `left_kidney` varchar(100) DEFAULT NULL,
  `spleen` varchar(100) DEFAULT NULL,
  `aorta` varchar(50) DEFAULT NULL,
  `pelvic_survey` varchar(50) DEFAULT NULL,
  `impression` varchar(255) DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=2333 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diag_xray`
--

DROP TABLE IF EXISTS `diag_xray`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diag_xray` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `performed_date` datetime NOT NULL,
  `indication_for_XRAY` varchar(100) DEFAULT NULL,
  `rotation` varchar(100) DEFAULT NULL,
  `inspiration` varchar(100) DEFAULT NULL,
  `projection` varchar(100) DEFAULT NULL,
  `trachea` varchar(100) DEFAULT NULL,
  `carina_and_bronchi` varchar(100) DEFAULT NULL,
  `hilar_structures` varchar(100) DEFAULT NULL,
  `lung_fields` varchar(100) DEFAULT NULL,
  `pleura` varchar(100) DEFAULT NULL,
  `heart_size` varchar(100) DEFAULT NULL,
  `heart_borders` varchar(100) DEFAULT NULL,
  `position_and_shape` varchar(100) DEFAULT NULL,
  `costophrenic_angles` varchar(100) DEFAULT NULL,
  `mediastinal_contours` varchar(100) DEFAULT NULL,
  `bones` varchar(100) DEFAULT NULL,
  `tubes_valves_devices` varchar(100) DEFAULT NULL,
  `notes` text DEFAULT NULL,
  `impression` varchar(255) DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=860 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `diagnostics_depts`
--

DROP TABLE IF EXISTS `diagnostics_depts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `diagnostics_depts` (
  `diag_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `short_name` varchar(30) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `url` varchar(255) DEFAULT NULL,
  `status` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`diag_id`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=9 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `doctor_notes`
--

DROP TABLE IF EXISTS `doctor_notes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `doctor_notes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `conducted_on` datetime DEFAULT NULL,
  `consulting_room` varchar(20) DEFAULT NULL,
  `location_id` int(11) DEFAULT NULL,
  `location_name` varchar(50) DEFAULT NULL,
  `completed_on` datetime DEFAULT NULL,
  `diagnosis` varchar(50) DEFAULT NULL,
  `med_pass_timing` varchar(20) DEFAULT NULL,
  `patient_medical_history` text DEFAULT NULL,
  `note` text DEFAULT NULL,
  `note_type` varchar(30) DEFAULT NULL,
  `presenting_complaint` text DEFAULT NULL,
  `history_of_presenting_complaint` text DEFAULT NULL,
  `past_medical_history` text DEFAULT NULL,
  `drug_history` text DEFAULT NULL,
  `surgical_history` text DEFAULT NULL,
  `obstetric_history` text DEFAULT NULL,
  `family_history` text DEFAULT NULL,
  `social_history` text DEFAULT NULL,
  `immunization_history` text DEFAULT NULL,
  `ocular_history` text DEFAULT NULL,
  `developmental_history` text DEFAULT NULL,
  `allergies` text DEFAULT NULL,
  `habits` text DEFAULT NULL,
  `systems_review` text DEFAULT NULL,
  `ideas_concerns_expectations` text DEFAULT NULL,
  `type_of_surgery` varchar(100) DEFAULT NULL,
  `length_of_surgery` varchar(12) DEFAULT NULL,
  `type_of_anesthesia` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=66135 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `drugadmin`
--

DROP TABLE IF EXISTS `drugadmin`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `drugadmin` (
  `dadmin_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `dept_id` int(11) NOT NULL,
  `trans_date` datetime NOT NULL,
  `nurse` varchar(50) DEFAULT NULL,
  `prescription_id` int(11) NOT NULL,
  `diagnosis` int(11) NOT NULL,
  `itemcode` varchar(20) DEFAULT NULL,
  `item_id` int(11) NOT NULL,
  `item` text DEFAULT NULL,
  `price` decimal(10,2) DEFAULT 0.00,
  `quantity` decimal(7,2) NOT NULL DEFAULT 1.00,
  `dosage` decimal(7,2) NOT NULL DEFAULT 1.00,
  `measure` varchar(20) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`dadmin_id`),
  KEY `patient_id` (`patient_id`,`nurse`,`trans_date`),
  KEY `itemcode` (`itemcode`),
  KEY `diagnosis` (`diagnosis`),
  KEY `dept_id` (`dept_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=103548 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `edi_patient_data_small`
--

DROP TABLE IF EXISTS `edi_patient_data_small`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `edi_patient_data_small` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `email` varchar(50) DEFAULT NULL,
  `Phone` varchar(20) DEFAULT NULL,
  `first_name` varchar(30) DEFAULT NULL,
  `mid_name` varchar(20) DEFAULT NULL,
  `last_name` varchar(20) DEFAULT NULL,
  `dob` varchar(15) DEFAULT NULL,
  `gender` varchar(1) DEFAULT NULL,
  `card_type` varchar(10) DEFAULT NULL,
  `patient_type` varchar(10) DEFAULT NULL,
  `sponsor` varchar(50) DEFAULT NULL,
  `marital_status` varchar(10) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `city` varchar(50) DEFAULT NULL,
  `state` varchar(50) DEFAULT NULL,
  `country` varchar(50) DEFAULT NULL,
  `state of origin` varchar(50) DEFAULT NULL,
  `org_id` varchar(10) DEFAULT NULL,
  `occupation` varchar(50) DEFAULT NULL,
  `religion` varchar(50) DEFAULT NULL,
  `languages` varchar(50) DEFAULT NULL,
  `nextofkin` varchar(100) DEFAULT NULL,
  `nextofkin_phone` varchar(20) DEFAULT NULL,
  `nextofkin_relationship` varchar(20) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=9866 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `emergency_button`
--

DROP TABLE IF EXISTS `emergency_button`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `emergency_button` (
  `emergency_id` int(11) NOT NULL AUTO_INCREMENT,
  `patient_id` int(11) NOT NULL,
  `location` varchar(100) NOT NULL,
  `time_sent` datetime NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL DEFAULT '0000-00-00 00:00:00' ON UPDATE current_timestamp(),
  `note` text NOT NULL,
  PRIMARY KEY (`emergency_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=75 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `expense`
--

DROP TABLE IF EXISTS `expense`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `expense` (
  `expense_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `user_id` int(11) NOT NULL,
  `expense_type_id` tinyint(4) DEFAULT NULL,
  `trans_date` datetime NOT NULL,
  `trans_type` varchar(20) NOT NULL,
  `description` tinytext NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `staff_id` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'completed',
  PRIMARY KEY (`expense_id`),
  KEY `trans_date` (`trans_date`,`trans_type`,`staff_id`),
  KEY `user_id` (`user_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=246 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `feature_releases`
--

DROP TABLE IF EXISTS `feature_releases`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `feature_releases` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `file_name` varchar(255) NOT NULL,
  `category` varchar(25) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `facility_id` int(11) DEFAULT NULL,
  `html` text DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `feature_releases_log`
--

DROP TABLE IF EXISTS `feature_releases_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `feature_releases_log` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `feature_releases_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `facility_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `fingerprint_device_attendance`
--

DROP TABLE IF EXISTS `fingerprint_device_attendance`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `fingerprint_device_attendance` (
  `attendance_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) DEFAULT NULL,
  `login_id` int(11) NOT NULL,
  `username` varchar(50) DEFAULT NULL,
  `clockin_date` date DEFAULT NULL,
  `clockin_time` time DEFAULT NULL,
  `timeinout` datetime DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `local_app_id` varchar(30) DEFAULT NULL,
  `status` tinyint(4) DEFAULT 1,
  PRIMARY KEY (`attendance_id`)
) ENGINE=InnoDB AUTO_INCREMENT=25284 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `full_blood_count`
--

DROP TABLE IF EXISTS `full_blood_count`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `full_blood_count` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `order_ref` varchar(25) NOT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `parameter` varchar(50) NOT NULL,
  `reference_range` varchar(50) DEFAULT NULL,
  `result` varchar(50) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=43 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `full_blood_count_template`
--

DROP TABLE IF EXISTS `full_blood_count_template`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `full_blood_count_template` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `parameter` varchar(50) NOT NULL,
  `reference_range` varchar(50) DEFAULT NULL,
  `result` varchar(50) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=22 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `group_organizations`
--

DROP TABLE IF EXISTS `group_organizations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `group_organizations` (
  `group_id` int(11) NOT NULL AUTO_INCREMENT,
  `group_name` varchar(255) NOT NULL,
  `group_master_id` int(11) NOT NULL,
  `group_master_admin_id` int(11) NOT NULL,
  `group_profile` text DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `phone` varchar(15) NOT NULL,
  `email` varchar(50) NOT NULL,
  `group_status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`group_id`),
  UNIQUE KEY `email` (`email`),
  KEY `group_master_id` (`group_master_id`),
  KEY `phone` (`phone`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hmo_master_list`
--

DROP TABLE IF EXISTS `hmo_master_list`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hmo_master_list` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `Name` varchar(100) DEFAULT NULL,
  `Address` varchar(255) DEFAULT NULL,
  `Contact` varchar(214) DEFAULT NULL,
  `Owner_facility` int(11) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 0,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=48 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_acceptance_lists`
--

DROP TABLE IF EXISTS `hrm_acceptance_lists`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_acceptance_lists` (
  `acceptance_id` int(11) NOT NULL AUTO_INCREMENT,
  `employee_id` varchar(20) NOT NULL,
  `employee_name` varchar(100) NOT NULL,
  `title` varchar(100) DEFAULT NULL,
  `start_date` date NOT NULL,
  `end_date` date NOT NULL,
  `acceptance_days` int(11) DEFAULT NULL,
  `work_days` int(11) NOT NULL,
  `project_code` varchar(20) DEFAULT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `po_number` varchar(30) DEFAULT NULL,
  `package_id` varchar(15) DEFAULT NULL,
  `batchno` varchar(15) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`acceptance_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_bank_exports_log`
--

DROP TABLE IF EXISTS `hrm_bank_exports_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_bank_exports_log` (
  `export_id` int(11) NOT NULL AUTO_INCREMENT,
  `employee_id` varchar(50) NOT NULL,
  `employee_name` varchar(100) NOT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `bank_id` int(11) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  PRIMARY KEY (`export_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_evaluation_entries`
--

DROP TABLE IF EXISTS `hrm_evaluation_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_evaluation_entries` (
  `salary_details_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `po_number_appraisal` varchar(30) DEFAULT NULL,
  `po_number_transport` varchar(30) DEFAULT NULL,
  `batchno` varchar(12) DEFAULT NULL,
  `salary_id` int(11) NOT NULL,
  `employee_id` varchar(20) DEFAULT NULL,
  `itemname` varchar(50) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `note` text DEFAULT NULL,
  PRIMARY KEY (`salary_details_id`),
  KEY `salary_id` (`salary_id`),
  KEY `facility_id` (`facility_id`),
  KEY `month` (`month`),
  KEY `employee_code` (`employee_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_facility_settings`
--

DROP TABLE IF EXISTS `hrm_facility_settings`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_facility_settings` (
  `settings_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `monthly_work_days` tinyint(4) NOT NULL DEFAULT 22,
  `default_tax_formula` int(11) NOT NULL DEFAULT 1,
  `minimum_daily_workhours` int(11) NOT NULL DEFAULT 3,
  `yearly_leave_days` tinyint(4) NOT NULL DEFAULT 30,
  `auto_calculate_overtime` tinyint(4) NOT NULL DEFAULT 0,
  `overtime_per_hour` decimal(10,2) DEFAULT NULL,
  `round_mins_tohour` tinyint(4) NOT NULL DEFAULT 30,
  PRIMARY KEY (`settings_id`)
) ENGINE=InnoDB AUTO_INCREMENT=21 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_facility_staff`
--

DROP TABLE IF EXISTS `hrm_facility_staff`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_facility_staff` (
  `facility_staff_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `login_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `status` tinyint(4) DEFAULT 1,
  PRIMARY KEY (`facility_staff_id`),
  KEY `facility_id` (`facility_id`),
  KEY `login_id` (`login_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_leave_entries`
--

DROP TABLE IF EXISTS `hrm_leave_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_leave_entries` (
  `leave_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `employee_id` int(11) NOT NULL,
  `start_date` date NOT NULL,
  `enddate` date NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `approved_by` int(11) DEFAULT NULL,
  `payed_or_not` tinyint(4) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`leave_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_loginlocation`
--

DROP TABLE IF EXISTS `hrm_loginlocation`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_loginlocation` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `user_id` int(11) NOT NULL,
  `ip` varchar(50) DEFAULT NULL,
  `country` varchar(50) DEFAULT NULL,
  `city` varchar(50) DEFAULT NULL,
  `region` varchar(50) DEFAULT NULL,
  `regionCode` varchar(12) DEFAULT NULL,
  `latitude` varchar(10) DEFAULT NULL,
  `longitude` varchar(10) DEFAULT NULL,
  `continent` varchar(25) DEFAULT NULL,
  `currency_symbol` varchar(7) DEFAULT NULL,
  `currency_code` varchar(10) DEFAULT NULL,
  `timezone` varchar(30) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=37413 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_overtime`
--

DROP TABLE IF EXISTS `hrm_overtime`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_overtime` (
  `overtime_id` int(11) NOT NULL AUTO_INCREMENT,
  `employee_id` varchar(15) NOT NULL,
  `employee_name` varchar(50) DEFAULT NULL,
  `package_id` int(11) DEFAULT NULL,
  `salary_package` varchar(100) DEFAULT NULL,
  `acceptance_days` int(11) DEFAULT NULL,
  `po_number` varchar(20) DEFAULT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `overtime_sunday` decimal(10,2) NOT NULL DEFAULT 0.00,
  `overtime_monsat` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`overtime_id`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=13 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_overtime_entries`
--

DROP TABLE IF EXISTS `hrm_overtime_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_overtime_entries` (
  `overtime_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `salary_id` int(11) NOT NULL,
  `employee_id` varchar(20) DEFAULT NULL,
  `itemname` varchar(50) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`overtime_id`),
  KEY `salary_id` (`salary_id`),
  KEY `facility_id` (`facility_id`),
  KEY `month` (`month`),
  KEY `employee_code` (`employee_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_performance_evaluations`
--

DROP TABLE IF EXISTS `hrm_performance_evaluations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_performance_evaluations` (
  `performance_id` int(11) NOT NULL AUTO_INCREMENT,
  `title` varchar(50) DEFAULT NULL,
  `employee_id` varchar(15) NOT NULL,
  `employee_name` varchar(50) DEFAULT NULL,
  `package_id` int(11) DEFAULT NULL,
  `salary_package` varchar(100) DEFAULT NULL,
  `acceptance_days` int(11) DEFAULT NULL,
  `po_number_appraisal` varchar(20) DEFAULT NULL,
  `po_number_transport` varchar(20) DEFAULT NULL,
  `batchno` varchar(12) DEFAULT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `appraisal` varchar(3) DEFAULT NULL,
  `trans_one` int(11) NOT NULL DEFAULT 0,
  `trans_two` int(11) NOT NULL DEFAULT 0,
  `trans_three` int(11) NOT NULL DEFAULT 0,
  `trans_four` int(11) NOT NULL DEFAULT 0,
  `trans_five` int(11) NOT NULL DEFAULT 0,
  `trans_six` int(11) NOT NULL DEFAULT 0,
  `trans_seven` int(11) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`performance_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_punishment_types`
--

DROP TABLE IF EXISTS `hrm_punishment_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_punishment_types` (
  `punishment_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `description` varchar(100) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`punishment_type_id`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_punitive_entries`
--

DROP TABLE IF EXISTS `hrm_punitive_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_punitive_entries` (
  `punitive_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `employee_id` int(11) NOT NULL,
  `punishment_type_id` tinyint(4) NOT NULL,
  `start_date` date NOT NULL,
  `enddate` date NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `approved_by` int(11) DEFAULT NULL,
  `payed_or_not` tinyint(4) NOT NULL,
  `pay_value` decimal(10,2) NOT NULL DEFAULT 0.00,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`punitive_id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_purchase_orders`
--

DROP TABLE IF EXISTS `hrm_purchase_orders`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_purchase_orders` (
  `po_id` int(11) NOT NULL AUTO_INCREMENT,
  `po_number` varchar(50) NOT NULL,
  `po_title` varchar(100) NOT NULL,
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) DEFAULT NULL,
  `status` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`po_id`)
) ENGINE=InnoDB AUTO_INCREMENT=57 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_resource_lists`
--

DROP TABLE IF EXISTS `hrm_resource_lists`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_resource_lists` (
  `resource_id` int(11) NOT NULL AUTO_INCREMENT,
  `title` varchar(50) DEFAULT NULL,
  `employee_id` varchar(20) NOT NULL,
  `employee_name` varchar(50) NOT NULL,
  `po_number` varchar(20) NOT NULL,
  `salary_package` varchar(100) DEFAULT NULL,
  `department` varchar(15) DEFAULT NULL,
  `project_code` varchar(15) DEFAULT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`resource_id`)
) ENGINE=InnoDB AUTO_INCREMENT=762 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_reward_entries`
--

DROP TABLE IF EXISTS `hrm_reward_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_reward_entries` (
  `reward_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `employee_id` int(11) NOT NULL,
  `reward_type_id` tinyint(4) NOT NULL,
  `start_date` date NOT NULL,
  `enddate` date NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `approved_by` int(11) DEFAULT NULL,
  `payed_or_not` tinyint(4) NOT NULL,
  `pay_value` decimal(10,2) NOT NULL DEFAULT 0.00,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`reward_id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_reward_types`
--

DROP TABLE IF EXISTS `hrm_reward_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_reward_types` (
  `punishment_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `description` varchar(100) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`punishment_type_id`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_salary_structures`
--

DROP TABLE IF EXISTS `hrm_salary_structures`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_salary_structures` (
  `structure_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `package_code` varchar(5) DEFAULT NULL,
  `name` varchar(255) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `gross` decimal(10,2) DEFAULT NULL,
  `basic_salary` decimal(10,2) DEFAULT NULL,
  `housing_allowance` decimal(10,2) DEFAULT NULL,
  `transport_allowance` decimal(10,2) DEFAULT NULL,
  `leave_allowance` decimal(10,2) DEFAULT NULL,
  `meal_subsidy` decimal(10,2) DEFAULT NULL,
  `other_allowance` decimal(10,2) DEFAULT NULL,
  `overtime_sunday` decimal(10,3) NOT NULL DEFAULT 0.000,
  `overtime_monsat` decimal(10,3) NOT NULL DEFAULT 0.000,
  `upload_format` tinyint(4) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`structure_id`),
  KEY `package_name_unique` (`name`) USING BTREE,
  KEY `package_code_unique` (`package_code`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=25 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_staff_attendance`
--

DROP TABLE IF EXISTS `hrm_staff_attendance`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_staff_attendance` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `staff_id` int(11) NOT NULL,
  `schedule_date` date NOT NULL,
  `schedule_shift` varchar(2) NOT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `nurses_id` (`staff_id`,`schedule_date`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=84781 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_staff_clockin_options`
--

DROP TABLE IF EXISTS `hrm_staff_clockin_options`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_staff_clockin_options` (
  `option_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`option_id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `hrm_staff_leave`
--

DROP TABLE IF EXISTS `hrm_staff_leave`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `hrm_staff_leave` (
  `leave_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `staff_id` int(11) NOT NULL,
  `leave_type` varchar(30) NOT NULL,
  `year` int(11) DEFAULT NULL,
  `start_date` date NOT NULL,
  `end_date` date NOT NULL,
  `days` int(11) DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`leave_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_emenike_17th_march_2024`
--

DROP TABLE IF EXISTS `inventory_emenike_17th_march_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_emenike_17th_march_2024` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `NAME` varchar(40) DEFAULT NULL,
  `CATEGORY` varchar(11) DEFAULT NULL,
  `QUANTITY` varchar(8) DEFAULT NULL,
  `COST` varchar(10) DEFAULT NULL,
  `PRICE` varchar(5) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=246 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_items_masterlist`
--

DROP TABLE IF EXISTS `inventory_items_masterlist`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_items_masterlist` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `itemName` varchar(67) DEFAULT NULL,
  `itemCategory` varchar(50) DEFAULT NULL,
  `dosage_form_id` varchar(14) DEFAULT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(17) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=1852 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_monthly_audit`
--

DROP TABLE IF EXISTS `inventory_monthly_audit`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_monthly_audit` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `location` varchar(50) DEFAULT NULL,
  `drug_code` varchar(12) DEFAULT NULL,
  `item_id` int(11) NOT NULL,
  `description` text NOT NULL,
  `opening_quantity` decimal(15,2) NOT NULL,
  `opening_cost` decimal(15,2) DEFAULT NULL,
  `closing_quantity` decimal(15,2) DEFAULT NULL,
  `closing_cost` decimal(15,2) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=26471 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_monthly_audit_test`
--

DROP TABLE IF EXISTS `inventory_monthly_audit_test`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_monthly_audit_test` (
  `facility_id` int(11) NOT NULL,
  `location` varchar(50) DEFAULT NULL,
  `drug_code` varchar(12) DEFAULT NULL,
  `item_id` int(11) NOT NULL,
  `description` text NOT NULL,
  `opening_quantity` decimal(15,2) NOT NULL,
  `opening_cost` decimal(15,2) DEFAULT NULL,
  `closing_quantity` decimal(15,2) DEFAULT NULL,
  `closing_cost` decimal(15,2) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_price__police_hospital_nhis`
--

DROP TABLE IF EXISTS `inventory_price__police_hospital_nhis`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_price__police_hospital_nhis` (
  `itemName` varchar(32) DEFAULT NULL,
  `form_id` varchar(2) DEFAULT NULL,
  `category_id` varchar(2) DEFAULT NULL,
  `strength` varchar(9) DEFAULT NULL,
  `salePrice` varchar(5) DEFAULT NULL,
  `facility_id` int(3) DEFAULT NULL,
  `billing_group` int(2) DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_price__police_hospital_no_nhis`
--

DROP TABLE IF EXISTS `inventory_price__police_hospital_no_nhis`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_price__police_hospital_no_nhis` (
  `itemName` varchar(32) DEFAULT NULL,
  `form_id` varchar(2) DEFAULT NULL,
  `category_id` varchar(2) DEFAULT NULL,
  `strength` varchar(9) DEFAULT NULL,
  `salePrice` varchar(5) DEFAULT NULL,
  `quantityInStock` varchar(5) DEFAULT NULL,
  `facility_id` int(3) DEFAULT NULL,
  `billing_group` int(2) DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_pricing_entries`
--

DROP TABLE IF EXISTS `inventory_pricing_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_pricing_entries` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `hmo_id` int(11) NOT NULL,
  `inventory_masterlist_id` int(11) NOT NULL,
  `quantity` int(11) NOT NULL DEFAULT 0,
  `buy_price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `sale_price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `outlet` int(11) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `date_modified` datetime DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `inventory_tracking`
--

DROP TABLE IF EXISTS `inventory_tracking`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `inventory_tracking` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `inventory_id` int(11) NOT NULL,
  `outlet_id` int(11) NOT NULL,
  `source_outlet_id` int(11) DEFAULT NULL,
  `dest_outlet_id` int(11) DEFAULT NULL,
  `quantity` int(11) NOT NULL,
  `old_quantity` int(11) DEFAULT NULL,
  `new_quantity` int(11) DEFAULT NULL,
  `current_cost` decimal(15,2) DEFAULT NULL,
  `current_sale_price` decimal(15,2) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `tracking_type` varchar(12) DEFAULT NULL,
  `adjustment_direction` tinyint(4) DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=15435 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `kashphlo_ledger_entries`
--

DROP TABLE IF EXISTS `kashphlo_ledger_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `kashphlo_ledger_entries` (
  `trans_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `idx` tinyint(4) DEFAULT NULL,
  `journal_id` int(11) NOT NULL,
  `trans_ref` varchar(50) NOT NULL,
  `invoice_ref` varchar(20) NOT NULL DEFAULT '0',
  `account_id` int(11) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `quantity` int(11) NOT NULL DEFAULT 1,
  `price` decimal(18,2) DEFAULT NULL,
  `amount` decimal(18,2) NOT NULL DEFAULT 0.00,
  `user_id` int(11) NOT NULL,
  `customer_id` int(11) DEFAULT NULL,
  `trans_type` varchar(10) DEFAULT NULL,
  `trans_date` timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  `service_type` varchar(100) DEFAULT NULL,
  `status` varchar(255) NOT NULL DEFAULT 'Pending',
  `invoice_status` varchar(1) NOT NULL DEFAULT 'u',
  `invoice_id` int(11) DEFAULT NULL,
  `account_period` varchar(10) DEFAULT NULL,
  `asset_type` smallint(6) DEFAULT NULL,
  PRIMARY KEY (`trans_id`),
  KEY `customer_id` (`customer_id`),
  KEY `account_code` (`account_id`),
  KEY `header_id` (`journal_id`),
  KEY `fiscal_year` (`account_period`),
  KEY `asset_type` (`asset_type`),
  KEY `facility_id` (`facility_id`),
  KEY `invoice_ref` (`invoice_ref`),
  KEY `invoice_status` (`invoice_status`)
) ENGINE=InnoDB AUTO_INCREMENT=467 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `key`
--

DROP TABLE IF EXISTS `key`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `key` (
  `id` int(5) NOT NULL,
  `name` varchar(50) NOT NULL,
  `description` text DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_bookings_inventory`
--

DROP TABLE IF EXISTS `lab_bookings_inventory`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_bookings_inventory` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `lab_id` int(11) NOT NULL,
  `order_ref` varchar(50) DEFAULT NULL,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `patient_id` int(11) DEFAULT NULL,
  `name` varchar(255) NOT NULL,
  `inventory_id` int(11) NOT NULL,
  `quantity` int(11) NOT NULL DEFAULT 0,
  `costPrice` decimal(15,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(15,2) NOT NULL DEFAULT 0.00,
  `amount` decimal(15,2) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`) USING BTREE,
  KEY `productLine` (`inventory_id`),
  KEY `expiry_date` (`amount`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=10 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_consumable_categories`
--

DROP TABLE IF EXISTS `lab_consumable_categories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_consumable_categories` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `category_name` varchar(255) DEFAULT NULL,
  `facility_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_covid19_tests`
--

DROP TABLE IF EXISTS `lab_covid19_tests`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_covid19_tests` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `order_ref` varchar(25) DEFAULT NULL,
  `sample_date` datetime DEFAULT NULL,
  `result_date` datetime DEFAULT NULL,
  `nasopharyngeal` tinyint(4) NOT NULL DEFAULT 0,
  `oropharyngeal` tinyint(4) NOT NULL DEFAULT 0,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `positive` tinyint(4) NOT NULL DEFAULT 0,
  `negative` tinyint(4) NOT NULL DEFAULT 0,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `infection_status` varchar(1) DEFAULT 'N',
  `extra_notes` text DEFAULT NULL,
  `sputum` tinyint(4) NOT NULL DEFAULT 0,
  `venous_blood` tinyint(4) NOT NULL DEFAULT 0,
  `others` tinyint(4) NOT NULL DEFAULT 0,
  `test_done` varchar(50) DEFAULT NULL,
  `labcode_specimen_used` varchar(50) DEFAULT NULL,
  `reference_range` varchar(15) DEFAULT NULL,
  `test_value` varchar(15) DEFAULT NULL,
  `comment` varchar(100) DEFAULT NULL,
  `general_comment` text DEFAULT NULL,
  `test_title` varchar(255) DEFAULT NULL,
  `test_by` varchar(100) DEFAULT NULL,
  `designation` varchar(50) DEFAULT NULL,
  `official_footer_text` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=310 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_inventory`
--

DROP TABLE IF EXISTS `lab_inventory`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_inventory` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `name` varchar(255) NOT NULL,
  `category` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `vendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `quantity` int(11) NOT NULL DEFAULT 0,
  `measure` varchar(15) DEFAULT NULL,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `costPrice` decimal(15,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(15,2) NOT NULL DEFAULT 0.00,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `note` varchar(255) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`) USING BTREE,
  KEY `productLine` (`category`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=49 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_result_formats`
--

DROP TABLE IF EXISTS `lab_result_formats`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_result_formats` (
  `format_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `single_or_group` varchar(1) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`format_id`)
) ENGINE=InnoDB AUTO_INCREMENT=9 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_result_parameters`
--

DROP TABLE IF EXISTS `lab_result_parameters`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_result_parameters` (
  `parameter_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `name` varchar(100) NOT NULL,
  `group_id` int(11) NOT NULL DEFAULT 0,
  `item_id` int(11) NOT NULL,
  `item_name` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `units` varchar(255) NOT NULL,
  `reference_range` varchar(255) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`parameter_id`),
  KEY `item_id` (`item_id`)
) ENGINE=InnoDB AUTO_INCREMENT=1583 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_groups`
--

DROP TABLE IF EXISTS `lab_test_groups`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_groups` (
  `group_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `group_code` varchar(255) NOT NULL,
  `name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `is_group_of_tests` tinyint(4) NOT NULL DEFAULT 0,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `account_id` int(11) NOT NULL DEFAULT 9,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  `old_group` int(11) DEFAULT NULL,
  `description_saved` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`group_id`)
) ENGINE=InnoDB AUTO_INCREMENT=2066 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_groups_1st_aug_2024`
--

DROP TABLE IF EXISTS `lab_test_groups_1st_aug_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_groups_1st_aug_2024` (
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `group_code` varchar(255) NOT NULL,
  `name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `is_group_of_tests` tinyint(4) NOT NULL DEFAULT 0,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `account_id` int(11) NOT NULL DEFAULT 9,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  `old_group` int(11) DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_groups_1st_aug_2024v2`
--

DROP TABLE IF EXISTS `lab_test_groups_1st_aug_2024v2`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_groups_1st_aug_2024v2` (
  `group_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `group_code` varchar(255) NOT NULL,
  `name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `is_group_of_tests` tinyint(4) NOT NULL DEFAULT 0,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `account_id` int(11) NOT NULL DEFAULT 9,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  `old_group` int(11) DEFAULT NULL,
  PRIMARY KEY (`group_id`)
) ENGINE=InnoDB AUTO_INCREMENT=1713 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_groups_8th_aug_2024`
--

DROP TABLE IF EXISTS `lab_test_groups_8th_aug_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_groups_8th_aug_2024` (
  `group_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `group_code` varchar(255) NOT NULL,
  `name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `is_group_of_tests` tinyint(4) NOT NULL DEFAULT 0,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `account_id` int(11) NOT NULL DEFAULT 9,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  `old_group` int(11) DEFAULT NULL,
  `description_saved` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`group_id`)
) ENGINE=InnoDB AUTO_INCREMENT=1827 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_items`
--

DROP TABLE IF EXISTS `lab_test_items`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_items` (
  `item_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `name` varchar(100) NOT NULL,
  `group_id` int(11) DEFAULT NULL,
  `group_id2` int(11) DEFAULT NULL,
  `group_code` varchar(50) NOT NULL,
  `subgroup_code` varchar(50) DEFAULT NULL,
  `description` text NOT NULL,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `base_price` decimal(15,2) DEFAULT NULL,
  `inhouse_price` decimal(15,2) DEFAULT NULL,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `test_type` tinyint(4) NOT NULL DEFAULT 1,
  `nhis_enabled` tinyint(4) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `NHIS_CODE` varchar(15) NOT NULL,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`item_id`),
  KEY `name` (`name`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=17456 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_items_1st_aug_2024`
--

DROP TABLE IF EXISTS `lab_test_items_1st_aug_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_items_1st_aug_2024` (
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `name` varchar(100) NOT NULL,
  `group_id` int(11) DEFAULT NULL,
  `group_id2` int(11) DEFAULT NULL,
  `group_code` varchar(50) NOT NULL,
  `subgroup_code` varchar(50) DEFAULT NULL,
  `description` text NOT NULL,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `base_price` decimal(15,2) DEFAULT NULL,
  `inhouse_price` decimal(15,2) DEFAULT NULL,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `test_type` tinyint(4) NOT NULL DEFAULT 1,
  `nhis_enabled` tinyint(4) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `NHIS_CODE` varchar(15) NOT NULL,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  KEY `name` (`name`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_items_1st_aug_2024v2`
--

DROP TABLE IF EXISTS `lab_test_items_1st_aug_2024v2`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_items_1st_aug_2024v2` (
  `item_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `name` varchar(100) NOT NULL,
  `group_id` int(11) DEFAULT NULL,
  `group_id2` int(11) DEFAULT NULL,
  `group_code` varchar(50) NOT NULL,
  `subgroup_code` varchar(50) DEFAULT NULL,
  `description` text NOT NULL,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `base_price` decimal(15,2) DEFAULT NULL,
  `inhouse_price` decimal(15,2) DEFAULT NULL,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `test_type` tinyint(4) NOT NULL DEFAULT 1,
  `nhis_enabled` tinyint(4) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `NHIS_CODE` varchar(15) NOT NULL,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`item_id`),
  KEY `name` (`name`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=13448 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lab_test_items_saved`
--

DROP TABLE IF EXISTS `lab_test_items_saved`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lab_test_items_saved` (
  `item_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `name` varchar(100) NOT NULL,
  `group_id` int(11) DEFAULT NULL,
  `group_id2` int(11) DEFAULT NULL,
  `group_code` varchar(50) NOT NULL,
  `description` text NOT NULL,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `test_type` tinyint(4) NOT NULL DEFAULT 1,
  `nhis_enabled` tinyint(4) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `NHIS_CODE` varchar(15) NOT NULL,
  `global_status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`item_id`),
  KEY `name` (`name`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=6539 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `labdata`
--

DROP TABLE IF EXISTS `labdata`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `labdata` (
  `lab_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `user_id` int(11) NOT NULL,
  `customer_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `order_ref` varchar(20) DEFAULT NULL,
  `lab_group_id` int(11) DEFAULT NULL,
  `code` varchar(100) DEFAULT NULL,
  `category` varchar(50) DEFAULT NULL,
  `account_id` int(11) DEFAULT NULL,
  `method_used` varchar(255) NOT NULL,
  `trans_date` datetime NOT NULL,
  `date_modified` datetime DEFAULT NULL,
  `title` varchar(100) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `sample` varchar(100) NOT NULL,
  `location` varchar(50) DEFAULT NULL,
  `equipment` varchar(100) DEFAULT NULL,
  `duration` varchar(25) DEFAULT NULL,
  `time_completed` datetime DEFAULT NULL,
  `note` text NOT NULL,
  `wet_preparation` varchar(255) NOT NULL,
  `culture` varchar(255) NOT NULL,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `status` varchar(15) NOT NULL DEFAULT 'pending',
  `cancellation_reason` varchar(255) DEFAULT NULL,
  `conducted_by` int(11) DEFAULT NULL,
  `authorized_by_pathologist` int(11) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `authorized_to_view` tinyint(4) NOT NULL DEFAULT 0,
  `amount_to_view` decimal(10,2) NOT NULL DEFAULT 0.00,
  `authorization_code` varchar(10) DEFAULT NULL,
  `dept` tinyint(4) NOT NULL DEFAULT 1,
  `lab_id_old` int(11) DEFAULT NULL,
  PRIMARY KEY (`lab_id`),
  KEY `user_id` (`user_id`,`customer_id`,`account_id`,`status`),
  KEY `trans_date` (`trans_date`),
  KEY `order_ref` (`order_ref`),
  KEY `code` (`code`),
  KEY `facility_id` (`facility_id`),
  KEY `lab_id_old` (`lab_id_old`),
  KEY `date_modified` (`date_modified`)
) ENGINE=InnoDB AUTO_INCREMENT=266824 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `labdata_booked_testitems`
--

DROP TABLE IF EXISTS `labdata_booked_testitems`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `labdata_booked_testitems` (
  `labdata_items_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) NOT NULL,
  `test_item_id` int(11) DEFAULT NULL,
  `order_ref` varchar(50) NOT NULL,
  `description` text NOT NULL,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`labdata_items_id`),
  KEY `labtest_reference` (`order_ref`),
  KEY `patient_id` (`patient_id`),
  KEY `lab_id` (`lab_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=350513 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `labdata_details`
--

DROP TABLE IF EXISTS `labdata_details`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `labdata_details` (
  `labdata_details_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `lab_id` int(11) NOT NULL,
  `test_item_id` int(11) DEFAULT NULL,
  `order_ref` varchar(50) NOT NULL,
  `description` text NOT NULL,
  `result_format` tinyint(4) NOT NULL DEFAULT 1,
  `investigation` varchar(50) DEFAULT NULL,
  `result` varchar(255) DEFAULT NULL,
  `units` varchar(20) DEFAULT '0',
  `reference_range` text DEFAULT NULL,
  `interpretation` varchar(15) DEFAULT NULL,
  `antibiotics` varchar(1) DEFAULT '',
  `rvalue` varchar(88) NOT NULL,
  `splus` varchar(20) NOT NULL,
  `s2plus` varchar(20) NOT NULL,
  `s3plus` varchar(20) NOT NULL,
  `oantigen` varchar(50) NOT NULL,
  `hantigen` varchar(50) NOT NULL,
  `sample` varchar(50) NOT NULL,
  `method_used` varchar(50) NOT NULL,
  `note` text NOT NULL,
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`labdata_details_id`),
  KEY `labtest_reference` (`order_ref`),
  KEY `patient_id` (`patient_id`),
  KEY `lab_id` (`lab_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=1603732 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `laboratory_tests`
--

DROP TABLE IF EXISTS `laboratory_tests`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `laboratory_tests` (
  `facility_id` int(11) NOT NULL DEFAULT 7,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `group_id` int(11) DEFAULT NULL,
  `test_name` varchar(100) NOT NULL,
  `description` text NOT NULL,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  UNIQUE KEY `name` (`test_name`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `likes`
--

DROP TABLE IF EXISTS `likes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `likes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` int(11) NOT NULL,
  `post_id` int(11) NOT NULL,
  `comment_id` int(11) NOT NULL DEFAULT 0,
  `post_type` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`),
  KEY `user_id` (`user_id`),
  KEY `item_id` (`post_id`)
) ENGINE=InnoDB AUTO_INCREMENT=89 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lis_equipment_categories`
--

DROP TABLE IF EXISTS `lis_equipment_categories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lis_equipment_categories` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `category_name` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `lis_equipments`
--

DROP TABLE IF EXISTS `lis_equipments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `lis_equipments` (
  `EquipmentID` int(11) NOT NULL AUTO_INCREMENT,
  `EquipmentName` varchar(100) DEFAULT NULL,
  `EquipmentType` varchar(50) DEFAULT NULL,
  `Category_id` int(11) DEFAULT NULL,
  `Manufacturer` varchar(100) DEFAULT NULL,
  `Model` varchar(50) DEFAULT NULL,
  `SerialNumber` varchar(50) DEFAULT NULL,
  `Location` varchar(100) DEFAULT NULL,
  `Department` varchar(100) DEFAULT NULL,
  `InstallationDate` date DEFAULT NULL,
  `LastMaintenanceDate` date DEFAULT NULL,
  `NextMaintenanceDue` date DEFAULT NULL,
  `CalibrationDate` date DEFAULT NULL,
  `MaintenanceProvider` varchar(100) DEFAULT NULL,
  `ServiceHistory` text DEFAULT NULL,
  `Status` varchar(50) DEFAULT NULL,
  `UsageFrequency` varchar(50) DEFAULT NULL,
  `UserManualDocuments` varchar(255) DEFAULT NULL,
  `WarrantyInformation` varchar(255) DEFAULT NULL,
  `Cost` decimal(10,2) DEFAULT NULL,
  `AdditionalNotes` text DEFAULT NULL,
  `facility_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `ip_address` varchar(30) DEFAULT NULL,
  `Last_result` text DEFAULT NULL,
  PRIMARY KEY (`EquipmentID`)
) ENGINE=InnoDB AUTO_INCREMENT=30 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `mcs_telemed_availability`
--

DROP TABLE IF EXISTS `mcs_telemed_availability`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `mcs_telemed_availability` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `login_id` int(11) NOT NULL,
  `name` varchar(100) NOT NULL,
  `title` varchar(100) DEFAULT NULL,
  `fee` decimal(15,2) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `telemed_status` tinyint(4) NOT NULL DEFAULT 0,
  `patient_status` varchar(15) DEFAULT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `date_modified` datetime DEFAULT NULL,
  `appid` int(11) DEFAULT NULL,
  `session_id` int(11) DEFAULT NULL,
  `telemed_url` varchar(255) DEFAULT NULL,
  `duration` int(11) DEFAULT NULL,
  `room` varchar(100) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `med_accesslog`
--

DROP TABLE IF EXISTS `med_accesslog`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `med_accesslog` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `datetime` datetime NOT NULL,
  `ip` varchar(255) NOT NULL,
  `lognote` text NOT NULL,
  `userid` varchar(255) NOT NULL,
  `login_success` int(1) NOT NULL DEFAULT 1,
  `browser` varchar(25) DEFAULT NULL,
  `browser_version` varchar(12) DEFAULT NULL,
  `is_mobile` tinyint(4) NOT NULL DEFAULT 0,
  `mobile` varchar(20) DEFAULT NULL,
  `platform` varchar(25) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=230471 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `media`
--

DROP TABLE IF EXISTS `media`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `media` (
  `media_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `service_id` int(11) DEFAULT NULL,
  `service` varchar(20) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `doctor_id` int(11) DEFAULT NULL,
  `filename` varchar(100) NOT NULL,
  `category` varchar(30) NOT NULL DEFAULT 'uncategorised',
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `title` varchar(50) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`media_id`),
  KEY `service` (`service`,`patient_id`,`created_at`,`title`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=11438 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_action_status`
--

DROP TABLE IF EXISTS `medikal_action_status`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_action_status` (
  `action_id` int(11) NOT NULL AUTO_INCREMENT,
  `action_name` varchar(50) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`action_id`)
) ENGINE=InnoDB AUTO_INCREMENT=16 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_activity_log`
--

DROP TABLE IF EXISTS `medikal_activity_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_activity_log` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `log_datetime` datetime NOT NULL,
  `ip` varchar(255) NOT NULL,
  `log_category` varchar(30) NOT NULL,
  `log_note` text NOT NULL,
  `userid` varchar(255) NOT NULL,
  `status` int(1) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`),
  KEY `log_category` (`log_category`)
) ENGINE=InnoDB AUTO_INCREMENT=350 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_api_credentials`
--

DROP TABLE IF EXISTS `medikal_api_credentials`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_api_credentials` (
  `cred_id` int(11) NOT NULL AUTO_INCREMENT,
  `org_name` varchar(100) NOT NULL,
  `description` varchar(255) DEFAULT NULL,
  `api_key` varchar(255) NOT NULL,
  `api_secret` varchar(255) NOT NULL,
  `date_issued` datetime NOT NULL DEFAULT current_timestamp(),
  `date_updated` datetime DEFAULT NULL,
  `phone` varchar(20) NOT NULL,
  `email` varchar(100) NOT NULL,
  `address` varchar(255) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`cred_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_billed_locations`
--

DROP TABLE IF EXISTS `medikal_billed_locations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_billed_locations` (
  `location_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`location_id`)
) ENGINE=InnoDB AUTO_INCREMENT=18 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_bills`
--

DROP TABLE IF EXISTS `medikal_bills`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_bills` (
  `bill_id` int(11) NOT NULL AUTO_INCREMENT,
  `ref_number` varchar(20) DEFAULT NULL,
  `order_ref` varchar(30) DEFAULT NULL,
  `db_or_cr` varchar(2) NOT NULL DEFAULT 'db',
  `facility_id` int(11) NOT NULL,
  `outlet_id` tinyint(4) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(255) NOT NULL,
  `patient_address` varchar(255) DEFAULT NULL,
  `patient_phone` varchar(255) DEFAULT NULL,
  `billing_group` int(11) NOT NULL,
  `bgrp_name` varchar(100) DEFAULT NULL,
  `insurance_info` varchar(255) DEFAULT NULL,
  `provider_name` varchar(255) NOT NULL,
  `provider_address` varchar(255) DEFAULT NULL,
  `provider_specialty` varchar(255) DEFAULT NULL,
  `date_of_bill` datetime NOT NULL,
  `dated_posted` datetime NOT NULL DEFAULT current_timestamp(),
  `diagnosis_code` varchar(255) DEFAULT NULL,
  `procedure_code` varchar(255) DEFAULT NULL,
  `price` decimal(10,2) NOT NULL,
  `quantity` int(11) NOT NULL DEFAULT 1,
  `all_quantity_remaining_` decimal(15,2) DEFAULT NULL,
  `amount` decimal(10,2) DEFAULT NULL,
  `item_id` int(11) NOT NULL,
  `name` varchar(100) NOT NULL,
  `description` text DEFAULT NULL,
  `category` varchar(30) NOT NULL,
  `sub_category_id` int(11) DEFAULT NULL,
  `sub_category_name` varchar(100) DEFAULT NULL,
  `summary_bill_category` varchar(50) DEFAULT NULL,
  `is_hmo` varchar(3) NOT NULL DEFAULT 'No',
  `deducted_item_id` int(11) DEFAULT NULL,
  `deducted_item_description` varchar(255) DEFAULT NULL,
  `deducted_item_price` decimal(15,2) DEFAULT NULL,
  `cost_price` decimal(15,2) NOT NULL DEFAULT 0.00,
  `posted_from_id` int(11) DEFAULT NULL,
  `posted_from_name` varchar(25) DEFAULT '',
  `posted_by` int(11) NOT NULL,
  `inventory_sale` tinyint(4) NOT NULL DEFAULT 0,
  `pos_sale` tinyint(4) NOT NULL DEFAULT 0,
  `insurance_name` varchar(255) DEFAULT NULL,
  `insurance_policy` varchar(255) DEFAULT NULL,
  `insurance_authorization` varchar(255) DEFAULT NULL,
  `mode_of_payment` varchar(255) NOT NULL,
  `signature` varchar(255) DEFAULT NULL,
  `notes` text DEFAULT NULL,
  `prescription_dosage_value` tinyint(4) DEFAULT NULL,
  `prescription_dosage_measure` varchar(15) DEFAULT NULL,
  `prescription_dosage_frequency_id` tinyint(4) DEFAULT NULL,
  `prescription_dosage_frequency_name` varchar(25) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `non_patient_sale` tinyint(4) DEFAULT NULL,
  PRIMARY KEY (`bill_id`)
) ENGINE=InnoDB AUTO_INCREMENT=237988 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_bloodbank_entries`
--

DROP TABLE IF EXISTS `medikal_bloodbank_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_bloodbank_entries` (
  `bloodentry_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `donor_id` int(11) DEFAULT NULL,
  `donor_relationship_id` int(11) DEFAULT NULL,
  `blood_group` varchar(7) NOT NULL,
  `geno_type` varchar(5) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `received_by` int(11) DEFAULT NULL,
  `bought_or_donated` tinyint(4) NOT NULL,
  `pay_value` decimal(10,2) NOT NULL DEFAULT 0.00,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`bloodentry_id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_clerking_dictionary`
--

DROP TABLE IF EXISTS `medikal_clerking_dictionary`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_clerking_dictionary` (
  `dictionary_id` int(11) NOT NULL AUTO_INCREMENT,
  `word_string` varchar(45) DEFAULT NULL,
  PRIMARY KEY (`dictionary_id`),
  KEY `word_string` (`word_string`)
) ENGINE=InnoDB AUTO_INCREMENT=98120 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_consultation_handwritten`
--

DROP TABLE IF EXISTS `medikal_consultation_handwritten`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_consultation_handwritten` (
  `handwritten_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note_filename` varchar(255) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`handwritten_id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_consultation_log`
--

DROP TABLE IF EXISTS `medikal_consultation_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_consultation_log` (
  `log_id` int(11) NOT NULL AUTO_INCREMENT,
  `patient_id` int(11) NOT NULL,
  `facility_id` int(11) NOT NULL,
  `log_time` datetime NOT NULL,
  `location` varchar(1) NOT NULL DEFAULT 'c',
  `note` text NOT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`log_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=34 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_consultation_pages`
--

DROP TABLE IF EXISTS `medikal_consultation_pages`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_consultation_pages` (
  `page_id` int(11) NOT NULL AUTO_INCREMENT,
  `page_name` varchar(45) DEFAULT NULL,
  `page_description` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`page_id`)
) ENGINE=InnoDB AUTO_INCREMENT=21 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_consultation_sessions`
--

DROP TABLE IF EXISTS `medikal_consultation_sessions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_consultation_sessions` (
  `session_id` int(11) NOT NULL AUTO_INCREMENT,
  `session_type` char(1) DEFAULT NULL,
  `title` varchar(255) DEFAULT NULL,
  `starttime_timestamp` varchar(20) DEFAULT NULL,
  `starttime` datetime NOT NULL,
  `endtime` datetime NOT NULL,
  `staff_id` int(11) NOT NULL,
  `staff_name` varchar(100) DEFAULT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` varchar(20) NOT NULL DEFAULT 'ongoing',
  `note` text DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `facility_id` int(11) NOT NULL,
  `appointment_id` int(11) DEFAULT NULL,
  `timeslot_id` tinyint(4) DEFAULT NULL,
  `duration` decimal(6,2) NOT NULL DEFAULT 15.00,
  `time_spent` int(11) NOT NULL DEFAULT 0,
  `initial_session_cost` decimal(10,2) NOT NULL DEFAULT 0.00,
  `session_payment_status` varchar(7) DEFAULT NULL,
  `hmo_id` int(11) NOT NULL DEFAULT 0,
  PRIMARY KEY (`session_id`),
  KEY `staff_id` (`staff_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=112 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_consultation_symptoms`
--

DROP TABLE IF EXISTS `medikal_consultation_symptoms`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_consultation_symptoms` (
  `symptoms_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `symptoms` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`symptoms_id`),
  KEY `patient_id` (`patient_id`),
  FULLTEXT KEY `symptoms` (`symptoms`)
) ENGINE=InnoDB AUTO_INCREMENT=28 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_controlcentre_permissions`
--

DROP TABLE IF EXISTS `medikal_controlcentre_permissions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_controlcentre_permissions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `permission_name` varchar(50) NOT NULL,
  `permission_code` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `created_time` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`),
  UNIQUE KEY `permission_name` (`permission_name`),
  UNIQUE KEY `permission_code` (`permission_code`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_countries`
--

DROP TABLE IF EXISTS `medikal_countries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_countries` (
  `country_id` int(11) NOT NULL AUTO_INCREMENT,
  `country_code` varchar(10) DEFAULT NULL,
  `country_name` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `currency` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `currency_code` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  `symbol` varchar(100) CHARACTER SET utf8 COLLATE utf8_general_ci DEFAULT NULL,
  PRIMARY KEY (`country_id`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=133 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_customer_wallet`
--

DROP TABLE IF EXISTS `medikal_customer_wallet`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_customer_wallet` (
  `wallet_id` int(11) NOT NULL AUTO_INCREMENT,
  `customer_id` int(11) NOT NULL,
  `current_balance` decimal(10,2) NOT NULL DEFAULT 0.00,
  `subscription_expiry_date` datetime DEFAULT NULL,
  `bonus_balance` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `last_modified` datetime DEFAULT NULL,
  `created_by` int(11) DEFAULT NULL,
  `last_subscription_date` datetime DEFAULT NULL,
  `is_recurrent` int(11) NOT NULL DEFAULT 0,
  `account_officer_id` int(11) DEFAULT NULL,
  `subscription_plan_id` int(11) NOT NULL DEFAULT 0,
  `currency` varchar(10) CHARACTER SET utf8 COLLATE utf8_general_ci NOT NULL DEFAULT '₦',
  PRIMARY KEY (`wallet_id`),
  KEY `customer_id` (`customer_id`)
) ENGINE=InnoDB AUTO_INCREMENT=28 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_default_permissions`
--

DROP TABLE IF EXISTS `medikal_default_permissions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_default_permissions` (
  `permissions_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_type` tinyint(4) NOT NULL,
  `type_name` varchar(50) NOT NULL,
  `permissions` text NOT NULL,
  `module_permissions` text DEFAULT NULL,
  `consultation_pages` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`permissions_id`),
  UNIQUE KEY `user_type` (`user_type`)
) ENGINE=InnoDB AUTO_INCREMENT=15 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_diagnosis`
--

DROP TABLE IF EXISTS `medikal_diagnosis`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_diagnosis` (
  `diagnosis_id` int(11) NOT NULL AUTO_INCREMENT,
  `diagnosis_code` varchar(20) NOT NULL,
  `short_name` varchar(100) NOT NULL,
  `description` text NOT NULL,
  `category` varchar(50) NOT NULL,
  `date_created` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_modified` datetime NOT NULL,
  `modified_by` int(11) NOT NULL,
  PRIMARY KEY (`diagnosis_id`)
) ENGINE=InnoDB AUTO_INCREMENT=18471 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_drug_dosage_forms`
--

DROP TABLE IF EXISTS `medikal_drug_dosage_forms`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_drug_dosage_forms` (
  `form_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) DEFAULT NULL,
  `form_name` varchar(50) NOT NULL,
  `description` varchar(100) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `button_color` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`form_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_drugadmin_options`
--

DROP TABLE IF EXISTS `medikal_drugadmin_options`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_drugadmin_options` (
  `drugadmin_options_id` int(11) NOT NULL AUTO_INCREMENT,
  `short_name` varchar(50) NOT NULL,
  `description` text NOT NULL,
  `hours` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`drugadmin_options_id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_drugadmin_reminders`
--

DROP TABLE IF EXISTS `medikal_drugadmin_reminders`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_drugadmin_reminders` (
  `reminder_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `reminder_type` int(11) NOT NULL,
  `reminder_date` date NOT NULL,
  `reminder_time` time NOT NULL,
  `intervals` tinyint(4) NOT NULL DEFAULT 0,
  `frequency` int(11) NOT NULL DEFAULT 0,
  `note` text DEFAULT NULL,
  `status` varchar(12) NOT NULL DEFAULT 'active',
  `title` varchar(100) DEFAULT NULL,
  PRIMARY KEY (`reminder_id`)
) ENGINE=InnoDB AUTO_INCREMENT=78 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_emergency_form`
--

DROP TABLE IF EXISTS `medikal_emergency_form`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_emergency_form` (
  `emergency_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `mode_of_arrival` varchar(30) DEFAULT NULL,
  `site_of_accident` varchar(255) DEFAULT NULL,
  `rta` varchar(15) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`emergency_id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_facility_actions`
--

DROP TABLE IF EXISTS `medikal_facility_actions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_facility_actions` (
  `action_id` int(11) NOT NULL AUTO_INCREMENT,
  `action_name` varchar(20) NOT NULL,
  `title` tinytext DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `facility_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `completed_by` int(11) DEFAULT NULL,
  `action_date` datetime NOT NULL DEFAULT current_timestamp(),
  `completed_date` datetime DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `action_status` varchar(10) NOT NULL DEFAULT 'pending',
  `dept` varchar(20) DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`action_id`)
) ENGINE=InnoDB AUTO_INCREMENT=70 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_facility_billing_plans`
--

DROP TABLE IF EXISTS `medikal_facility_billing_plans`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_facility_billing_plans` (
  `billing_plan_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `charge_facility` varchar(1) NOT NULL DEFAULT 'N',
  `price` decimal(8,2) NOT NULL DEFAULT 0.00,
  `period` varchar(10) DEFAULT NULL,
  `description` text DEFAULT NULL,
  PRIMARY KEY (`billing_plan_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_facility_patients`
--

DROP TABLE IF EXISTS `medikal_facility_patients`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_facility_patients` (
  `facility_patients_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `login_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `status` tinyint(4) DEFAULT 1,
  PRIMARY KEY (`facility_patients_id`),
  KEY `facility_id` (`facility_id`),
  KEY `login_id` (`login_id`)
) ENGINE=InnoDB AUTO_INCREMENT=99283 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_facility_staff`
--

DROP TABLE IF EXISTS `medikal_facility_staff`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_facility_staff` (
  `facility_staff_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `login_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `status` tinyint(4) DEFAULT 1,
  PRIMARY KEY (`facility_staff_id`) USING BTREE,
  KEY `facility_id` (`facility_id`),
  KEY `login_id` (`login_id`)
) ENGINE=InnoDB AUTO_INCREMENT=657 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_facility_transactions`
--

DROP TABLE IF EXISTS `medikal_facility_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_facility_transactions` (
  `transaction_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `transaction_type` varchar(20) NOT NULL,
  `module` varchar(12) DEFAULT NULL,
  `date_of_transaction` datetime NOT NULL DEFAULT current_timestamp(),
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `purpose` text DEFAULT NULL,
  `item_qty` decimal(10,2) NOT NULL DEFAULT 0.00,
  `remark` text DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`transaction_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_facility_types`
--

DROP TABLE IF EXISTS `medikal_facility_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_facility_types` (
  `type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`type_id`),
  UNIQUE KEY `name` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_feature_permissions`
--

DROP TABLE IF EXISTS `medikal_feature_permissions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_feature_permissions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `permission_name` varchar(50) NOT NULL,
  `permission_code` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `created_time` timestamp NOT NULL DEFAULT current_timestamp(),
  `perm_type` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  UNIQUE KEY `permission_name` (`permission_name`),
  UNIQUE KEY `permission_code` (`permission_code`)
) ENGINE=InnoDB AUTO_INCREMENT=45 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_history_types`
--

DROP TABLE IF EXISTS `medikal_history_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_history_types` (
  `history_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(100) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`history_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_hmo_authorisations`
--

DROP TABLE IF EXISTS `medikal_hmo_authorisations`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_hmo_authorisations` (
  `authorisation_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(50) DEFAULT NULL,
  `authorisation_code` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `amount` decimal(10,2) DEFAULT NULL,
  `hmo` int(11) NOT NULL,
  `hmo_rep` varchar(50) DEFAULT NULL,
  `staff_contact` varchar(50) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` varchar(12) NOT NULL DEFAULT 'pending',
  `date_approved` datetime DEFAULT NULL,
  `status_by` int(11) DEFAULT NULL,
  `status_by_name` varchar(100) DEFAULT NULL,
  `status_note` text DEFAULT NULL,
  PRIMARY KEY (`authorisation_id`)
) ENGINE=InnoDB AUTO_INCREMENT=758 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_hmo_invoices`
--

DROP TABLE IF EXISTS `medikal_hmo_invoices`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_hmo_invoices` (
  `invoice_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(50) DEFAULT NULL,
  `hmo_id` int(11) NOT NULL,
  `invoice_items` text DEFAULT NULL,
  `discount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `tax` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `approved_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`invoice_id`)
) ENGINE=InnoDB AUTO_INCREMENT=16 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_icd10_categories`
--

DROP TABLE IF EXISTS `medikal_icd10_categories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_icd10_categories` (
  `diagnosis_categories_id` int(11) NOT NULL AUTO_INCREMENT,
  `category_code` varchar(5) DEFAULT NULL,
  `category_title` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`diagnosis_categories_id`)
) ENGINE=InnoDB AUTO_INCREMENT=24629 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_icd10_codes`
--

DROP TABLE IF EXISTS `medikal_icd10_codes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_icd10_codes` (
  `diagnosis_codes_id` int(11) NOT NULL AUTO_INCREMENT,
  `category_code` varchar(5) DEFAULT NULL,
  `diagnosis_code` varchar(12) DEFAULT NULL,
  `full_code` varchar(12) DEFAULT NULL,
  `abbreviated_description` varchar(255) DEFAULT NULL,
  `full_description` varchar(255) DEFAULT NULL,
  `category_title` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`diagnosis_codes_id`)
) ENGINE=InnoDB AUTO_INCREMENT=71705 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_immunisation_schedules`
--

DROP TABLE IF EXISTS `medikal_immunisation_schedules`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_immunisation_schedules` (
  `schedule_id` int(11) NOT NULL AUTO_INCREMENT,
  `schedule_ref` varchar(100) DEFAULT NULL,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `immunisation_type_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `expected_start_date` datetime NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `date_done` datetime NOT NULL,
  `note` text NOT NULL,
  PRIMARY KEY (`schedule_id`),
  KEY `patient_id` (`patient_id`,`expected_start_date`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=2441 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_immunisation_types`
--

DROP TABLE IF EXISTS `medikal_immunisation_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_immunisation_types` (
  `immunisation_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `shortcode` varchar(50) NOT NULL,
  `name` varchar(100) NOT NULL,
  `description` text NOT NULL,
  `age_in_weeks` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`immunisation_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=43 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_incident_reports`
--

DROP TABLE IF EXISTS `medikal_incident_reports`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_incident_reports` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime NOT NULL,
  `note` text NOT NULL,
  `incendent_time` datetime DEFAULT NULL,
  `follow_up_action` text DEFAULT NULL,
  `follow_up_time` datetime DEFAULT NULL,
  `supervisor` int(11) DEFAULT NULL,
  `category` varchar(30) DEFAULT NULL,
  `location` varchar(255) DEFAULT NULL,
  `description` text DEFAULT NULL,
  PRIMARY KEY (`id`) USING BTREE,
  KEY `user_id` (`created_by`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=108 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_inventory_categories`
--

DROP TABLE IF EXISTS `medikal_inventory_categories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_inventory_categories` (
  `category_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `category_name` varchar(50) NOT NULL,
  `description` varchar(100) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `button_color` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`category_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=24 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_invoice_templates`
--

DROP TABLE IF EXISTS `medikal_invoice_templates`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_invoice_templates` (
  `template_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(100) NOT NULL,
  `description` text DEFAULT NULL,
  `url` varchar(255) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`template_id`)
) ENGINE=InnoDB AUTO_INCREMENT=16 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_invoices`
--

DROP TABLE IF EXISTS `medikal_invoices`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_invoices` (
  `invoice_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `invoice_date` datetime NOT NULL DEFAULT current_timestamp(),
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `consultant_id` int(11) DEFAULT NULL,
  `mode_of_payment` varchar(30) DEFAULT NULL,
  `admission_date` date DEFAULT NULL,
  `ward_bed` varchar(100) DEFAULT NULL,
  `trans_ref` varchar(15) DEFAULT NULL,
  `invoice_ref` varchar(20) DEFAULT NULL,
  `transaction_ids` text NOT NULL,
  `patient_age` smallint(6) DEFAULT NULL,
  `med_claim` decimal(10,2) DEFAULT NULL,
  `tax` decimal(10,2) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`invoice_id`),
  KEY `facility_id` (`facility_id`),
  KEY `billing_group` (`billing_group`),
  KEY `invoice_ref` (`invoice_ref`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=12586 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_medical_symptoms`
--

DROP TABLE IF EXISTS `medikal_medical_symptoms`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_medical_symptoms` (
  `symptoms_id` int(11) NOT NULL AUTO_INCREMENT,
  `codes` varchar(50) DEFAULT NULL,
  `name` varchar(50) DEFAULT NULL,
  `icd10_codes` varchar(25) DEFAULT NULL,
  `category` varchar(20) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `body_part` varchar(4) DEFAULT NULL,
  PRIMARY KEY (`symptoms_id`),
  UNIQUE KEY `codes` (`codes`)
) ENGINE=InnoDB AUTO_INCREMENT=183 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_module_permissions`
--

DROP TABLE IF EXISTS `medikal_module_permissions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_module_permissions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `permission_name` varchar(30) NOT NULL,
  `permission_code` varchar(30) NOT NULL,
  `allow_admin` tinyint(4) NOT NULL DEFAULT 0,
  `description` text DEFAULT NULL,
  `created_time` timestamp NOT NULL DEFAULT current_timestamp(),
  `facility_type` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  UNIQUE KEY `permission_name` (`permission_name`),
  UNIQUE KEY `permission_code` (`permission_code`)
) ENGINE=InnoDB AUTO_INCREMENT=56 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_modules_switcher`
--

DROP TABLE IF EXISTS `medikal_modules_switcher`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_modules_switcher` (
  `modules_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `module_link` varchar(25) DEFAULT NULL,
  `module_name` varchar(25) DEFAULT NULL,
  `created_by` int(11) NOT NULL DEFAULT 1,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `status` int(11) NOT NULL,
  PRIMARY KEY (`modules_id`),
  KEY `facility_id_index` (`facility_id`),
  KEY `status_index` (`status`)
) ENGINE=InnoDB AUTO_INCREMENT=45 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_morbidity_data`
--

DROP TABLE IF EXISTS `medikal_morbidity_data`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_morbidity_data` (
  `disease_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `code_version` tinyint(4) NOT NULL DEFAULT 10,
  `diagnosis` text NOT NULL,
  `diagnosis_code` varchar(15) DEFAULT NULL,
  `age` decimal(6,2) DEFAULT NULL,
  `gender` varchar(1) DEFAULT NULL,
  `city` varchar(50) DEFAULT NULL,
  `country` varchar(50) DEFAULT NULL,
  `race` varchar(20) DEFAULT NULL,
  `underlying_conditions` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `remark` text DEFAULT NULL,
  PRIMARY KEY (`disease_id`)
) ENGINE=InnoDB AUTO_INCREMENT=63 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_page_performance_log`
--

DROP TABLE IF EXISTS `medikal_page_performance_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_page_performance_log` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `elapsedTime` varchar(12) NOT NULL,
  `memoryUsage` varchar(12) NOT NULL,
  `pageURL` varchar(255) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=25205 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patient_allergies`
--

DROP TABLE IF EXISTS `medikal_patient_allergies`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patient_allergies` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `allergy` text NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `posted_by` int(11) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patient_invoices`
--

DROP TABLE IF EXISTS `medikal_patient_invoices`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patient_invoices` (
  `invoice_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(50) DEFAULT NULL,
  `hmo_id` int(11) NOT NULL,
  `invoice_items` text DEFAULT NULL,
  `discount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `tax` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `approved_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`invoice_id`)
) ENGINE=InnoDB AUTO_INCREMENT=33 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patient_visit_log`
--

DROP TABLE IF EXISTS `medikal_patient_visit_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patient_visit_log` (
  `visit_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `visit_start` datetime NOT NULL DEFAULT current_timestamp(),
  `visit_end` datetime DEFAULT NULL,
  `duration_in_seconds` int(11) DEFAULT NULL,
  `visit_charge` decimal(8,2) DEFAULT NULL,
  `visit_date` date NOT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`visit_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patients_diagnosis`
--

DROP TABLE IF EXISTS `medikal_patients_diagnosis`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patients_diagnosis` (
  `diagnosis_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `code_version` tinyint(4) NOT NULL DEFAULT 10,
  `diagnosis` text NOT NULL,
  `diagnosis_codes` varchar(120) DEFAULT NULL,
  `code_description` varchar(255) DEFAULT NULL,
  `age` decimal(6,2) DEFAULT NULL,
  `gender` varchar(1) DEFAULT NULL,
  `city` varchar(50) DEFAULT NULL,
  `race` varchar(20) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `doctor_id` int(11) DEFAULT NULL,
  `remark` text DEFAULT NULL,
  PRIMARY KEY (`diagnosis_id`),
  KEY `diagnosis_codes` (`diagnosis_codes`)
) ENGINE=InnoDB AUTO_INCREMENT=140 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patients_fluid_balance`
--

DROP TABLE IF EXISTS `medikal_patients_fluid_balance`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patients_fluid_balance` (
  `fluidentry_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `entry_date` date NOT NULL,
  `entry_time` time NOT NULL,
  `fluidtype_id` tinyint(4) NOT NULL,
  `fluidtype_name` varchar(50) DEFAULT NULL,
  `fluid_qty` decimal(10,2) NOT NULL DEFAULT 0.00,
  `inorout` varchar(3) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`fluidentry_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=18447 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patients_fluidtypes`
--

DROP TABLE IF EXISTS `medikal_patients_fluidtypes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patients_fluidtypes` (
  `fluidtype_id` int(11) NOT NULL AUTO_INCREMENT,
  `fluidtype_name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `inorout` varchar(3) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`fluidtype_id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_patients_history`
--

DROP TABLE IF EXISTS `medikal_patients_history`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_patients_history` (
  `history_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `history_type_id` tinyint(4) NOT NULL DEFAULT 1,
  `history_note` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`history_id`),
  KEY `facility_id` (`facility_id`),
  KEY `history_type_id` (`history_type_id`),
  KEY `patient_id` (`patient_id`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=43 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_payment_transactions`
--

DROP TABLE IF EXISTS `medikal_payment_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_payment_transactions` (
  `payment_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `customer_id` int(11) NOT NULL,
  `customer_email` varchar(50) NOT NULL,
  `reference` varchar(50) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `fees` decimal(10,2) NOT NULL DEFAULT 0.00,
  `tax` decimal(10,2) NOT NULL DEFAULT 0.00,
  `payment_date` datetime NOT NULL DEFAULT current_timestamp(),
  `payment_gateway_id` int(11) DEFAULT NULL,
  `payment_status` varchar(10) NOT NULL DEFAULT 'pending',
  `currency` varchar(7) DEFAULT NULL,
  `payment_type` varchar(15) DEFAULT NULL,
  `ip_address` varchar(25) DEFAULT NULL,
  `card_type` varchar(15) DEFAULT NULL,
  `country_code` varchar(12) DEFAULT NULL,
  `last4` varchar(5) DEFAULT NULL,
  PRIMARY KEY (`payment_id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_periodic_frequency`
--

DROP TABLE IF EXISTS `medikal_periodic_frequency`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_periodic_frequency` (
  `frequency_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(15) NOT NULL,
  `number_of_days` int(11) NOT NULL,
  PRIMARY KEY (`frequency_id`)
) ENGINE=InnoDB AUTO_INCREMENT=9 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_permissions`
--

DROP TABLE IF EXISTS `medikal_permissions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_permissions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `permission_name` varchar(50) NOT NULL,
  `permission_code` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `created_time` timestamp NOT NULL DEFAULT current_timestamp(),
  `facility_type` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  UNIQUE KEY `permission_name` (`permission_name`),
  UNIQUE KEY `permission_code` (`permission_code`)
) ENGINE=InnoDB AUTO_INCREMENT=84 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_positions`
--

DROP TABLE IF EXISTS `medikal_positions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_positions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `position_name` varchar(30) NOT NULL,
  `description` text DEFAULT NULL,
  `permissions_id` tinyint(4) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `position_name` (`position_name`),
  KEY `permissions_id` (`permissions_id`)
) ENGINE=InnoDB AUTO_INCREMENT=13 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_prescription_details`
--

DROP TABLE IF EXISTS `medikal_prescription_details`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_prescription_details` (
  `prescription_details_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `prescription_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `drug_code` varchar(50) NOT NULL,
  `dosage` decimal(8,2) NOT NULL,
  `measure` varchar(10) NOT NULL,
  `prescription_option` tinyint(4) NOT NULL,
  `cost` decimal(10,2) NOT NULL,
  `startdate` datetime NOT NULL,
  `enddate` datetime DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `note` text NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`prescription_details_id`),
  KEY `patient_id` (`prescription_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=715216 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_prescription_schedule`
--

DROP TABLE IF EXISTS `medikal_prescription_schedule`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_prescription_schedule` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `dept_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `prescription_id` int(11) NOT NULL,
  `entry_date` datetime NOT NULL,
  `item_id` int(11) DEFAULT NULL,
  `item` text DEFAULT NULL,
  `price` decimal(10,2) DEFAULT 0.00,
  `quantity` decimal(7,2) NOT NULL DEFAULT 1.00,
  `dosage` decimal(7,2) NOT NULL DEFAULT 1.00,
  `measure` varchar(20) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `status` varchar(12) NOT NULL DEFAULT 'pending',
  `reminder_status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  KEY `patient_id` (`patient_id`,`entry_date`),
  KEY `dept_id` (`dept_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3545 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_prescriptions`
--

DROP TABLE IF EXISTS `medikal_prescriptions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_prescriptions` (
  `prescription_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `diagnosis` int(11) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `patient_phone` varchar(15) DEFAULT NULL,
  `patient_location` varchar(20) DEFAULT NULL,
  `user_id` int(11) NOT NULL,
  `doctor` int(30) DEFAULT 0,
  `prescription_date` datetime NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `note` text DEFAULT NULL,
  `paid_to_view` int(11) NOT NULL DEFAULT 0,
  `amount_to_view` decimal(8,2) NOT NULL DEFAULT 0.00,
  `authorization_code` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`prescription_id`),
  KEY `patient_id` (`patient_id`,`doctor`,`prescription_date`),
  KEY `appointment_type` (`diagnosis`),
  KEY `facility_id` (`facility_id`),
  FULLTEXT KEY `note` (`note`)
) ENGINE=InnoDB AUTO_INCREMENT=251361 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_saas_facilities`
--

DROP TABLE IF EXISTS `medikal_saas_facilities`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_saas_facilities` (
  `facility_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_type` tinyint(4) NOT NULL DEFAULT 1,
  `package_type` tinyint(4) NOT NULL DEFAULT 1,
  `is_group` int(11) NOT NULL DEFAULT 0,
  `group_id` int(11) DEFAULT NULL,
  `group_master` tinyint(4) DEFAULT NULL,
  `username` varchar(25) DEFAULT NULL,
  `facility_name` varchar(255) DEFAULT NULL,
  `facility_short_name` varchar(11) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `facility_address` varchar(255) DEFAULT NULL,
  `facility_phone` varchar(100) DEFAULT NULL,
  `facility_email` varchar(255) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `city` varchar(100) DEFAULT NULL,
  `state` varchar(100) DEFAULT NULL,
  `country` varchar(100) DEFAULT NULL,
  `website` varchar(100) DEFAULT NULL,
  `location` varchar(100) DEFAULT NULL,
  `tag_line` varchar(100) DEFAULT NULL,
  `facility_prefix` varchar(20) DEFAULT NULL,
  `is_setup` tinyint(4) NOT NULL DEFAULT 0,
  `language` varchar(100) NOT NULL DEFAULT 'en_gb',
  `logo_img_url` varchar(255) DEFAULT NULL,
  `background_img_url` varchar(255) DEFAULT NULL,
  `max_doctors` smallint(6) NOT NULL DEFAULT 2,
  `max_patients` int(11) NOT NULL DEFAULT 1000,
  `max_users` smallint(6) NOT NULL DEFAULT 50,
  `billing_plan_id` tinyint(4) NOT NULL DEFAULT 1,
  `accounting_period` int(11) DEFAULT NULL,
  `account_running_date` date DEFAULT NULL,
  `cash_account` tinyint(4) NOT NULL DEFAULT 1,
  `daily_closing_time` varchar(10) DEFAULT NULL,
  `drugadmin_auto_billing` tinyint(4) NOT NULL DEFAULT 1,
  `patients_account_type` tinyint(4) NOT NULL DEFAULT 2,
  `patients_parent_account` tinyint(4) NOT NULL DEFAULT 3,
  `percentage_general_tax` tinyint(4) NOT NULL DEFAULT 5,
  `percentage_on_bed` tinyint(4) NOT NULL DEFAULT 30,
  `pharmacy_price_option` tinyint(4) NOT NULL DEFAULT 1,
  `pos_account` tinyint(4) NOT NULL DEFAULT 20,
  `pos_percentage_increase` tinyint(4) NOT NULL DEFAULT 10,
  `salary_account` tinyint(4) NOT NULL DEFAULT 84,
  `shift_manager` int(11) NOT NULL DEFAULT 0,
  `staff_account_type` tinyint(4) NOT NULL DEFAULT 6,
  `staff_parent_account` tinyint(4) NOT NULL DEFAULT 2,
  `force_pharmpay_amount` tinyint(4) NOT NULL DEFAULT 0,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `subscription_payment_due` date DEFAULT NULL,
  `hmo_status` tinyint(4) NOT NULL DEFAULT 0,
  `isdemo` tinyint(4) NOT NULL DEFAULT 1,
  `demo_expires` date DEFAULT NULL,
  `last_daily_closing` datetime DEFAULT NULL,
  `card_payment_charge` decimal(10,2) NOT NULL DEFAULT 0.00,
  `default_billing_group` int(11) DEFAULT NULL,
  `staff_clockin_option` tinyint(4) NOT NULL DEFAULT 1,
  `facility_invoice_message` text DEFAULT NULL,
  `send_clockin_message` tinyint(4) NOT NULL DEFAULT 0,
  `send_clockin_sms` tinyint(4) NOT NULL DEFAULT 0,
  `patient_clockin_message` text DEFAULT NULL,
  `patient_clockout_message` text DEFAULT NULL,
  `send_registration_message` tinyint(4) NOT NULL DEFAULT 0,
  `patient_registration_message` text DEFAULT NULL,
  `patient_birthday_message` text DEFAULT NULL,
  `patient_birthday_sms` tinytext DEFAULT NULL,
  `send_birthday_message` tinyint(4) NOT NULL DEFAULT 0,
  `send_birthday_sms` tinyint(4) NOT NULL DEFAULT 0,
  `cash_report_cutoff` date NOT NULL DEFAULT '1990-01-01',
  `force_accesscontrol_login` tinyint(4) NOT NULL DEFAULT 0,
  `post_lab_bill` tinyint(4) NOT NULL DEFAULT 1,
  `force_patient_clockin_b4update` tinyint(4) NOT NULL DEFAULT 1,
  `sms_units` int(11) NOT NULL DEFAULT 0,
  `email_units` int(11) NOT NULL DEFAULT 0,
  `use_defaultgroup_allinventory` tinyint(4) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `allow_telemedicine` tinyint(4) NOT NULL DEFAULT 0,
  `default_telemed_duration` decimal(6,2) NOT NULL DEFAULT 15.00,
  `telemed_billing_category` tinyint(4) NOT NULL DEFAULT 1,
  `telemed_appointment_price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `telemed_units` decimal(15,2) NOT NULL DEFAULT 0.00,
  `telemed_rate` decimal(12,2) NOT NULL DEFAULT 0.00,
  `telemed_session_duration` int(11) NOT NULL DEFAULT 15,
  `currency` varchar(10) CHARACTER SET utf8 COLLATE utf8_general_ci NOT NULL DEFAULT '₦',
  `timezone` varchar(50) DEFAULT NULL,
  `covid_official_text` text DEFAULT NULL,
  `covid_stategov_logourl` varchar(255) DEFAULT NULL,
  `covid_stategov_verifyurl` varchar(255) DEFAULT NULL,
  `covid_header_one` varchar(255) DEFAULT NULL,
  `covid_header_two` varchar(255) DEFAULT NULL,
  `laboratory_email` varchar(100) DEFAULT NULL,
  `laboratory_phone` varchar(15) DEFAULT NULL,
  `laboratory_logo` varchar(255) DEFAULT NULL,
  `force_payb4_service` int(11) NOT NULL DEFAULT 0,
  `pay_to_queue` int(11) NOT NULL DEFAULT 0,
  `default_invoice_template` smallint(6) NOT NULL DEFAULT 1,
  `feature_permissions` text DEFAULT NULL,
  `use_tag_numbers` tinyint(4) NOT NULL DEFAULT 0,
  `activate_qms` tinyint(4) NOT NULL DEFAULT 0,
  `qms_server_ip` varchar(100) DEFAULT NULL,
  `qms_server_url` varchar(100) DEFAULT NULL,
  `qms_printer_url` varchar(100) DEFAULT NULL,
  `send_location_login_warning` tinyint(4) NOT NULL DEFAULT 0,
  `lab_authorization_option` tinyint(4) NOT NULL DEFAULT 0,
  `prescription_authorization_option` tinyint(4) NOT NULL DEFAULT 0,
  `bill_payment_message` text DEFAULT NULL,
  `bill_payment_url` varchar(255) DEFAULT NULL,
  `excluded_rooms` text DEFAULT NULL,
  `auto_bill_registration` tinyint(4) NOT NULL DEFAULT 0,
  `auto_bill_consultation` tinyint(4) NOT NULL DEFAULT 0,
  `consultation_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `personal_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `family_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `family_member_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `lab_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `imaging_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `antenatal_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `ambulatory_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `ivf_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `prevent_multiple_logins` tinyint(4) NOT NULL DEFAULT 0,
  `default_clockin_dept` smallint(6) NOT NULL DEFAULT 11,
  `default_clockin_qmsname` varchar(100) NOT NULL DEFAULT 'nurse',
  `default_clockin_message` varchar(100) NOT NULL DEFAULT 'Awaiting Nursing Station',
  `use_default_pricing_imaging` tinyint(4) NOT NULL DEFAULT 0,
  `use_hmo_pricelist` tinyint(4) NOT NULL DEFAULT 0,
  `bill_email_message` text DEFAULT NULL,
  `receipt_email_message` text DEFAULT NULL,
  `labresult_email_message` text DEFAULT NULL,
  `bill_sms_message` varchar(255) DEFAULT NULL,
  `receipt_sms_message` varchar(255) DEFAULT NULL,
  `labresult_sms_message` varchar(255) DEFAULT NULL,
  `send_bill_sms` tinyint(4) NOT NULL DEFAULT 0,
  `send_receipt_sms` tinyint(4) NOT NULL DEFAULT 0,
  `send_bill_onsave` tinyint(4) NOT NULL DEFAULT 0,
  `send_receipt_onsave` tinyint(4) NOT NULL DEFAULT 0,
  `send_patient_prescription` tinyint(4) NOT NULL DEFAULT 0,
  `send_prescription_reminders` tinyint(4) NOT NULL DEFAULT 0,
  `prescription_email_message` text DEFAULT NULL,
  `prescription_sms_message` text DEFAULT NULL,
  `prescription_reminder_email_message` text DEFAULT NULL,
  `prescription_reminder_sms_message` text DEFAULT NULL,
  `medikalai_units` int(11) DEFAULT NULL,
  `use_my_testparams` tinyint(4) NOT NULL DEFAULT 0,
  `indicate_is_staff` tinyint(4) DEFAULT 0,
  `activate_sales_packages` tinyint(4) NOT NULL DEFAULT 0,
  `non_patient_button` tinyint(4) NOT NULL DEFAULT 0,
  `facility_dedicated_ip` tinyint(4) DEFAULT NULL,
  `activate_notev2` tinyint(4) NOT NULL DEFAULT 0,
  `is_icdcode_mandatory` tinyint(4) NOT NULL DEFAULT 1,
  `facility_code` varchar(30) DEFAULT NULL,
  `triage_user_id` varchar(100) DEFAULT NULL,
  PRIMARY KEY (`facility_id`),
  UNIQUE KEY `hospital_prefix` (`facility_prefix`),
  UNIQUE KEY `username` (`username`)
) ENGINE=InnoDB AUTO_INCREMENT=143 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_saas_facilities_10th_june_2024`
--

DROP TABLE IF EXISTS `medikal_saas_facilities_10th_june_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_saas_facilities_10th_june_2024` (
  `facility_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_type` tinyint(4) NOT NULL DEFAULT 1,
  `package_type` tinyint(4) NOT NULL DEFAULT 1,
  `is_group` int(11) NOT NULL DEFAULT 0,
  `group_id` int(11) DEFAULT NULL,
  `group_master` tinyint(4) DEFAULT NULL,
  `username` varchar(25) DEFAULT NULL,
  `facility_name` varchar(255) DEFAULT NULL,
  `facility_short_name` varchar(11) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `facility_address` varchar(255) DEFAULT NULL,
  `facility_phone` varchar(100) DEFAULT NULL,
  `facility_email` varchar(255) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `city` varchar(100) DEFAULT NULL,
  `state` varchar(100) DEFAULT NULL,
  `country` varchar(100) DEFAULT NULL,
  `website` varchar(100) DEFAULT NULL,
  `location` varchar(100) DEFAULT NULL,
  `tag_line` varchar(100) DEFAULT NULL,
  `facility_prefix` varchar(20) DEFAULT NULL,
  `is_setup` tinyint(4) NOT NULL DEFAULT 0,
  `language` varchar(100) NOT NULL DEFAULT 'en_gb',
  `logo_img_url` varchar(255) DEFAULT NULL,
  `background_img_url` varchar(255) DEFAULT NULL,
  `max_doctors` smallint(6) NOT NULL DEFAULT 2,
  `max_patients` int(11) NOT NULL DEFAULT 1000,
  `max_users` smallint(6) NOT NULL DEFAULT 50,
  `billing_plan_id` tinyint(4) NOT NULL DEFAULT 1,
  `accounting_period` int(11) DEFAULT NULL,
  `account_running_date` date DEFAULT NULL,
  `cash_account` tinyint(4) NOT NULL DEFAULT 1,
  `daily_closing_time` varchar(10) DEFAULT NULL,
  `drugadmin_auto_billing` tinyint(4) NOT NULL DEFAULT 1,
  `patients_account_type` tinyint(4) NOT NULL DEFAULT 2,
  `patients_parent_account` tinyint(4) NOT NULL DEFAULT 3,
  `percentage_general_tax` tinyint(4) NOT NULL DEFAULT 5,
  `percentage_on_bed` tinyint(4) NOT NULL DEFAULT 30,
  `pharmacy_price_option` tinyint(4) NOT NULL DEFAULT 1,
  `pos_account` tinyint(4) NOT NULL DEFAULT 20,
  `pos_percentage_increase` tinyint(4) NOT NULL DEFAULT 10,
  `salary_account` tinyint(4) NOT NULL DEFAULT 84,
  `shift_manager` int(11) NOT NULL DEFAULT 0,
  `staff_account_type` tinyint(4) NOT NULL DEFAULT 6,
  `staff_parent_account` tinyint(4) NOT NULL DEFAULT 2,
  `force_pharmpay_amount` tinyint(4) NOT NULL DEFAULT 0,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  `subscription_payment_due` date DEFAULT NULL,
  `hmo_status` tinyint(4) NOT NULL DEFAULT 0,
  `isdemo` tinyint(4) NOT NULL DEFAULT 1,
  `demo_expires` date DEFAULT NULL,
  `last_daily_closing` datetime DEFAULT NULL,
  `card_payment_charge` decimal(10,2) NOT NULL DEFAULT 0.00,
  `default_billing_group` int(11) DEFAULT NULL,
  `staff_clockin_option` tinyint(4) NOT NULL DEFAULT 1,
  `facility_invoice_message` text DEFAULT NULL,
  `send_clockin_message` tinyint(4) NOT NULL DEFAULT 0,
  `send_clockin_sms` tinyint(4) NOT NULL DEFAULT 0,
  `patient_clockin_message` text DEFAULT NULL,
  `patient_clockout_message` text DEFAULT NULL,
  `send_registration_message` tinyint(4) NOT NULL DEFAULT 0,
  `patient_registration_message` text DEFAULT NULL,
  `patient_birthday_message` text DEFAULT NULL,
  `patient_birthday_sms` tinytext DEFAULT NULL,
  `send_birthday_message` tinyint(4) NOT NULL DEFAULT 0,
  `send_birthday_sms` tinyint(4) NOT NULL DEFAULT 0,
  `cash_report_cutoff` date NOT NULL DEFAULT '1990-01-01',
  `force_accesscontrol_login` tinyint(4) NOT NULL DEFAULT 0,
  `post_lab_bill` tinyint(4) NOT NULL DEFAULT 1,
  `force_patient_clockin_b4update` tinyint(4) NOT NULL DEFAULT 1,
  `sms_units` int(11) NOT NULL DEFAULT 0,
  `email_units` int(11) NOT NULL DEFAULT 0,
  `use_defaultgroup_allinventory` tinyint(4) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `allow_telemedicine` tinyint(4) NOT NULL DEFAULT 0,
  `default_telemed_duration` decimal(6,2) NOT NULL DEFAULT 15.00,
  `telemed_billing_category` tinyint(4) NOT NULL DEFAULT 1,
  `telemed_appointment_price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `telemed_units` decimal(15,2) NOT NULL DEFAULT 0.00,
  `telemed_rate` decimal(12,2) NOT NULL DEFAULT 0.00,
  `telemed_session_duration` int(11) NOT NULL DEFAULT 15,
  `currency` varchar(10) CHARACTER SET utf8 COLLATE utf8_general_ci NOT NULL DEFAULT '₦',
  `timezone` varchar(50) DEFAULT NULL,
  `covid_official_text` text DEFAULT NULL,
  `covid_stategov_logourl` varchar(255) DEFAULT NULL,
  `covid_stategov_verifyurl` varchar(255) DEFAULT NULL,
  `covid_header_one` varchar(255) DEFAULT NULL,
  `covid_header_two` varchar(255) DEFAULT NULL,
  `laboratory_email` varchar(100) DEFAULT NULL,
  `laboratory_phone` varchar(15) DEFAULT NULL,
  `laboratory_logo` varchar(255) DEFAULT NULL,
  `force_payb4_service` int(11) NOT NULL DEFAULT 0,
  `pay_to_queue` int(11) NOT NULL DEFAULT 0,
  `default_invoice_template` smallint(6) NOT NULL DEFAULT 1,
  `feature_permissions` text DEFAULT NULL,
  `use_tag_numbers` tinyint(4) NOT NULL DEFAULT 0,
  `activate_qms` tinyint(4) NOT NULL DEFAULT 0,
  `qms_server_ip` varchar(100) DEFAULT NULL,
  `qms_server_url` varchar(100) DEFAULT NULL,
  `qms_printer_url` varchar(100) DEFAULT NULL,
  `send_location_login_warning` tinyint(4) NOT NULL DEFAULT 0,
  `lab_authorization_option` tinyint(4) NOT NULL DEFAULT 0,
  `prescription_authorization_option` tinyint(4) NOT NULL DEFAULT 0,
  `bill_payment_message` text DEFAULT NULL,
  `bill_payment_url` varchar(255) DEFAULT NULL,
  `excluded_rooms` text DEFAULT NULL,
  `auto_bill_registration` tinyint(4) NOT NULL DEFAULT 0,
  `auto_bill_consultation` tinyint(4) NOT NULL DEFAULT 0,
  `consultation_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `personal_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `family_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `family_member_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `lab_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `imaging_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `antenatal_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `ambulatory_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `ivf_reg_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `prevent_multiple_logins` tinyint(4) NOT NULL DEFAULT 0,
  `default_clockin_dept` smallint(6) NOT NULL DEFAULT 11,
  `default_clockin_qmsname` varchar(100) NOT NULL DEFAULT 'nurse',
  `default_clockin_message` varchar(100) NOT NULL DEFAULT 'Awaiting Nursing Station',
  `use_default_pricing_imaging` tinyint(4) NOT NULL DEFAULT 0,
  `use_hmo_pricelist` tinyint(4) NOT NULL DEFAULT 0,
  `bill_email_message` text DEFAULT NULL,
  `receipt_email_message` text DEFAULT NULL,
  `labresult_email_message` text DEFAULT NULL,
  `bill_sms_message` varchar(255) DEFAULT NULL,
  `receipt_sms_message` varchar(255) DEFAULT NULL,
  `labresult_sms_message` varchar(255) DEFAULT NULL,
  `send_bill_sms` tinyint(4) NOT NULL DEFAULT 0,
  `send_receipt_sms` tinyint(4) NOT NULL DEFAULT 0,
  `send_bill_onsave` tinyint(4) NOT NULL DEFAULT 0,
  `send_receipt_onsave` tinyint(4) NOT NULL DEFAULT 0,
  `send_patient_prescription` tinyint(4) NOT NULL DEFAULT 0,
  `send_prescription_reminders` tinyint(4) NOT NULL DEFAULT 0,
  `prescription_email_message` text DEFAULT NULL,
  `prescription_sms_message` text DEFAULT NULL,
  `prescription_reminder_email_message` text DEFAULT NULL,
  `prescription_reminder_sms_message` text DEFAULT NULL,
  PRIMARY KEY (`facility_id`),
  UNIQUE KEY `hospital_prefix` (`facility_prefix`),
  UNIQUE KEY `username` (`username`)
) ENGINE=InnoDB AUTO_INCREMENT=143 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_saas_groups`
--

DROP TABLE IF EXISTS `medikal_saas_groups`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_saas_groups` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` varchar(15) NOT NULL DEFAULT 'active',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_sales_outlets`
--

DROP TABLE IF EXISTS `medikal_sales_outlets`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_sales_outlets` (
  `sales_outlet_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 2,
  `name` varchar(50) NOT NULL,
  `outlet_number` int(11) NOT NULL DEFAULT 1,
  `outlet_type` tinyint(4) NOT NULL DEFAULT 1,
  `is_drug_outlet` tinyint(1) NOT NULL,
  `created_by` int(11) NOT NULL DEFAULT 0,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `dept_head` int(11) DEFAULT NULL,
  `chart_of_account_db` int(11) NOT NULL DEFAULT 39,
  `chart_of_account_cr` int(11) NOT NULL DEFAULT 11,
  `display_as_module` int(11) NOT NULL DEFAULT 0,
  `display_on_menu` int(11) NOT NULL DEFAULT 0,
  `display` tinyint(4) NOT NULL DEFAULT 1,
  `status` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`sales_outlet_id`)
) ENGINE=InnoDB AUTO_INCREMENT=70 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_sales_packages`
--

DROP TABLE IF EXISTS `medikal_sales_packages`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_sales_packages` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `name` varchar(255) NOT NULL,
  `description` text DEFAULT NULL,
  `fixed_amount` decimal(10,2) NOT NULL,
  `automated_discount` decimal(10,2) NOT NULL,
  `date_created` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_modified` datetime DEFAULT NULL,
  `modified_by` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `duration_in_months` tinyint(4) DEFAULT NULL,
  `percentage_value` decimal(15,2) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=12 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_sales_packages_items`
--

DROP TABLE IF EXISTS `medikal_sales_packages_items`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_sales_packages_items` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `package_id` int(11) NOT NULL,
  `service_category` varchar(20) NOT NULL,
  `service_sub_category` int(11) DEFAULT NULL,
  `item_id` int(11) NOT NULL,
  `item_name` varchar(255) DEFAULT NULL,
  `quantity` decimal(10,2) NOT NULL DEFAULT 1.00,
  `discount_percentage` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=95 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_sales_packages_transactions`
--

DROP TABLE IF EXISTS `medikal_sales_packages_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_sales_packages_transactions` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `package_members_ids` text DEFAULT NULL,
  `package_master_id` int(11) DEFAULT NULL,
  `package_id` int(11) NOT NULL,
  `service_category` varchar(20) NOT NULL,
  `item_id` int(11) NOT NULL,
  `item_name` varchar(255) DEFAULT NULL,
  `item_price` decimal(15,2) DEFAULT NULL,
  `date_posted` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_services`
--

DROP TABLE IF EXISTS `medikal_services`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_services` (
  `service_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(255) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `service_type` tinyint(4) NOT NULL DEFAULT 0,
  `category` varchar(50) DEFAULT NULL,
  `sub_category_id` int(11) DEFAULT NULL,
  `sub_category_name` varchar(100) DEFAULT NULL,
  `income_or_expense` varchar(10) DEFAULT 'Income',
  `account_id` int(11) DEFAULT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `price` decimal(12,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `NHIS_CODE` varchar(12) DEFAULT NULL,
  `procedure_code` varchar(12) DEFAULT NULL,
  `comment` varchar(100) DEFAULT NULL,
  `summary_bill_category` varchar(50) DEFAULT NULL,
  PRIMARY KEY (`service_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=14013 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_services_1st_august_2024`
--

DROP TABLE IF EXISTS `medikal_services_1st_august_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_services_1st_august_2024` (
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(255) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `service_type` tinyint(4) NOT NULL DEFAULT 0,
  `category` varchar(50) DEFAULT NULL,
  `sub_category_id` int(11) DEFAULT NULL,
  `sub_category_name` varchar(100) DEFAULT NULL,
  `income_or_expense` varchar(10) DEFAULT 'Income',
  `account_id` int(11) DEFAULT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `price` decimal(12,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `NHIS_CODE` varchar(12) DEFAULT NULL,
  `procedure_code` varchar(12) DEFAULT NULL,
  `comment` varchar(100) DEFAULT NULL,
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_services_1st_august_2024v2`
--

DROP TABLE IF EXISTS `medikal_services_1st_august_2024v2`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_services_1st_august_2024v2` (
  `service_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(255) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `service_type` tinyint(4) NOT NULL DEFAULT 0,
  `category` varchar(50) DEFAULT NULL,
  `sub_category_id` int(11) DEFAULT NULL,
  `sub_category_name` varchar(100) DEFAULT NULL,
  `income_or_expense` varchar(10) DEFAULT 'Income',
  `account_id` int(11) DEFAULT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `price` decimal(12,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `NHIS_CODE` varchar(12) DEFAULT NULL,
  `procedure_code` varchar(12) DEFAULT NULL,
  `comment` varchar(100) DEFAULT NULL,
  PRIMARY KEY (`service_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=10298 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_services_saved_19th_may_2024`
--

DROP TABLE IF EXISTS `medikal_services_saved_19th_may_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_services_saved_19th_may_2024` (
  `service_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(255) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `service_type` tinyint(4) NOT NULL DEFAULT 0,
  `category` varchar(50) DEFAULT NULL,
  `sub_category_id` int(11) DEFAULT NULL,
  `sub_category_name` varchar(100) DEFAULT NULL,
  `income_or_expense` varchar(10) DEFAULT 'Income',
  `account_id` int(11) DEFAULT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `price` decimal(12,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `custom_price_1` decimal(8,2) NOT NULL DEFAULT 0.00,
  `NHIS_CODE` varchar(12) DEFAULT NULL,
  `procedure_code` varchar(12) DEFAULT NULL,
  `comment` varchar(100) DEFAULT NULL,
  PRIMARY KEY (`service_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7374 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_shift_log`
--

DROP TABLE IF EXISTS `medikal_shift_log`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_shift_log` (
  `shift_log_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `date_modified` datetime NOT NULL,
  `note` text NOT NULL,
  `dept_id` int(11) NOT NULL,
  `shift` tinyint(4) NOT NULL DEFAULT 0,
  `flag` tinyint(4) NOT NULL DEFAULT 0,
  `service` varchar(10) NOT NULL DEFAULT 'shiftlog',
  PRIMARY KEY (`shift_log_id`),
  KEY `user_id` (`created_by`,`flag`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=19859 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_soap_entries`
--

DROP TABLE IF EXISTS `medikal_soap_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_soap_entries` (
  `soap_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `subjective_cc` text DEFAULT NULL,
  `subjective_hpi` text DEFAULT NULL,
  `subjective_extra` text DEFAULT NULL,
  `objective` text DEFAULT NULL,
  `assessment` text DEFAULT NULL,
  `plan` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`soap_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_statuses`
--

DROP TABLE IF EXISTS `medikal_statuses`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_statuses` (
  `status_id` int(11) NOT NULL AUTO_INCREMENT,
  `status` tinyint(4) NOT NULL,
  `name` varchar(15) NOT NULL,
  `class` varchar(50) NOT NULL,
  `icon` varchar(50) NOT NULL,
  PRIMARY KEY (`status_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_support_tickets`
--

DROP TABLE IF EXISTS `medikal_support_tickets`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_support_tickets` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `ticket_no` varchar(100) NOT NULL,
  `facility_id` int(11) NOT NULL,
  `title` varchar(255) NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `modified_by_user` tinyint(4) NOT NULL DEFAULT 1,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `category` varchar(50) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=57 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_telemed_payments`
--

DROP TABLE IF EXISTS `medikal_telemed_payments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_telemed_payments` (
  `payment_id` int(11) NOT NULL AUTO_INCREMENT,
  `customer_id` int(11) NOT NULL,
  `facility_id` int(11) NOT NULL,
  `appointment_id` int(11) NOT NULL,
  `payment_date` datetime NOT NULL DEFAULT current_timestamp(),
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  PRIMARY KEY (`payment_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_telemedicine`
--

DROP TABLE IF EXISTS `medikal_telemedicine`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_telemedicine` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(255) DEFAULT NULL,
  `phone` varchar(30) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `title` varchar(100) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `symptoms` text DEFAULT NULL,
  `doctor_id` int(30) DEFAULT 0,
  `session_date` datetime NOT NULL,
  `timeslot_id` tinyint(4) NOT NULL,
  `starttime_timestamp` varchar(20) DEFAULT NULL,
  `booking_timezone` varchar(50) DEFAULT NULL,
  `app_starttime` time DEFAULT NULL,
  `app_endtime` time DEFAULT NULL,
  `duration` decimal(10,2) NOT NULL DEFAULT 15.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `status` varchar(40) NOT NULL DEFAULT 'pending',
  `time_used` int(11) DEFAULT 0,
  `cancel_reason` text DEFAULT NULL,
  `reschedule_reason` text DEFAULT NULL,
  `upload_status` tinyint(4) NOT NULL DEFAULT 0,
  `price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `payment_status` varchar(10) NOT NULL DEFAULT 'unpaid',
  `meeting_code` varchar(15) DEFAULT NULL,
  `password` varchar(20) DEFAULT NULL,
  `meeting_ready` tinyint(4) DEFAULT 0,
  PRIMARY KEY (`id`),
  KEY `patient_id` (`patient_id`,`doctor_id`,`session_date`,`status`),
  KEY `facility_id` (`facility_id`),
  KEY `timeslot_id` (`timeslot_id`)
) ENGINE=InnoDB AUTO_INCREMENT=45 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_ticket_thread`
--

DROP TABLE IF EXISTS `medikal_ticket_thread`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_ticket_thread` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `ticket_id` int(11) NOT NULL,
  `ticket_no` varchar(100) NOT NULL,
  `facility_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `is_support_response` tinyint(4) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `note` text NOT NULL,
  `image_path` varchar(255) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=172 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_timeslots`
--

DROP TABLE IF EXISTS `medikal_timeslots`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_timeslots` (
  `timeslot_id` int(11) NOT NULL AUTO_INCREMENT,
  `sn` int(2) DEFAULT NULL,
  `hr` int(2) DEFAULT NULL,
  `slot` varchar(5) DEFAULT NULL,
  `mathslot` decimal(4,2) DEFAULT NULL,
  `ampm` varchar(2) DEFAULT NULL,
  `workhrs` varchar(1) DEFAULT NULL,
  PRIMARY KEY (`timeslot_id`)
) ENGINE=InnoDB AUTO_INCREMENT=97 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_treatment_plan_details`
--

DROP TABLE IF EXISTS `medikal_treatment_plan_details`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_treatment_plan_details` (
  `plandetails_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `plan_id` int(11) NOT NULL,
  `title` varchar(100) NOT NULL,
  `note` text NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`plandetails_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_treatment_plans`
--

DROP TABLE IF EXISTS `medikal_treatment_plans`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_treatment_plans` (
  `plan_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `title` varchar(255) NOT NULL,
  `start_date` date NOT NULL,
  `end_date` date DEFAULT NULL,
  `diagnosis` int(11) DEFAULT NULL,
  `doctor_id` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  `goal` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `date_modified` datetime DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`plan_id`)
) ENGINE=InnoDB AUTO_INCREMENT=158 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_types_of_appointments`
--

DROP TABLE IF EXISTS `medikal_types_of_appointments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_types_of_appointments` (
  `appointment_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(255) NOT NULL,
  `description` tinytext DEFAULT NULL,
  PRIMARY KEY (`appointment_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=19 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_user_chats`
--

DROP TABLE IF EXISTS `medikal_user_chats`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_user_chats` (
  `chat_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `posted_by` int(11) NOT NULL,
  `posted_to` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `is_image` tinyint(4) NOT NULL DEFAULT 0,
  `img_url` varchar(255) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`chat_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=908 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_user_roles`
--

DROP TABLE IF EXISTS `medikal_user_roles`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_user_roles` (
  `id` int(4) NOT NULL AUTO_INCREMENT,
  `role_name` varchar(50) NOT NULL DEFAULT 'no_name',
  `permission` text DEFAULT NULL,
  `history` text DEFAULT NULL,
  `modify_id` varchar(35) NOT NULL,
  `modify_time` timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  `create_id` varchar(35) NOT NULL,
  `create_time` timestamp NOT NULL DEFAULT '0000-00-00 00:00:00',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=36 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_user_sessions`
--

DROP TABLE IF EXISTS `medikal_user_sessions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_user_sessions` (
  `session_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `login_id` int(11) NOT NULL,
  `session_code` varchar(50) NOT NULL,
  `session_details` text DEFAULT NULL,
  `date_loggedin` datetime NOT NULL DEFAULT current_timestamp(),
  `date_last_updated` datetime DEFAULT NULL,
  `login_status` tinyint(4) NOT NULL DEFAULT 1,
  `password_status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`session_id`)
) ENGINE=InnoDB AUTO_INCREMENT=83073 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_waitinglist_messages`
--

DROP TABLE IF EXISTS `medikal_waitinglist_messages`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_waitinglist_messages` (
  `message_id` int(11) NOT NULL AUTO_INCREMENT,
  `dept` tinyint(4) NOT NULL,
  `message` varchar(100) NOT NULL,
  `push_title` varchar(100) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `message_for` varchar(30) NOT NULL,
  `action` varchar(50) DEFAULT NULL,
  `action_code` varchar(30) DEFAULT NULL,
  `call_to_action` tinyint(4) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `qms_name` varchar(30) DEFAULT NULL,
  PRIMARY KEY (`message_id`),
  UNIQUE KEY `message` (`message`)
) ENGINE=InnoDB AUTO_INCREMENT=68 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medikal_wallet_transactions`
--

DROP TABLE IF EXISTS `medikal_wallet_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medikal_wallet_transactions` (
  `transaction_id` int(11) NOT NULL AUTO_INCREMENT,
  `customer_id` int(11) NOT NULL,
  `appointment_id` int(11) DEFAULT NULL,
  `transaction_type` varchar(25) DEFAULT NULL,
  `amount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `note` text DEFAULT NULL,
  `cred_or_db` varchar(2) DEFAULT NULL,
  PRIMARY KEY (`transaction_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `medilkal_pos_onholds`
--

DROP TABLE IF EXISTS `medilkal_pos_onholds`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `medilkal_pos_onholds` (
  `hold_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) NOT NULL,
  `order_data` text NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`hold_id`)
) ENGINE=InnoDB AUTO_INCREMENT=28 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `menus`
--

DROP TABLE IF EXISTS `menus`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `menus` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `title` varchar(40) DEFAULT NULL,
  `level` tinyint(4) NOT NULL DEFAULT 1,
  `menutype` tinyint(4) DEFAULT 0,
  `link` varchar(100) DEFAULT NULL,
  `order` tinyint(4) NOT NULL DEFAULT 0,
  `position` smallint(6) NOT NULL DEFAULT 1,
  `icon` varchar(100) DEFAULT NULL,
  `remark` tinytext DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `level` (`level`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `notes`
--

DROP TABLE IF EXISTS `notes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `notes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `patient_phone` varchar(15) DEFAULT NULL,
  `service_id` int(11) NOT NULL,
  `service` varchar(20) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `date_modified` timestamp NULL DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `note` text NOT NULL,
  `note_type` varchar(30) DEFAULT NULL,
  `note_option_type` varchar(100) DEFAULT NULL,
  `location` tinyint(4) NOT NULL DEFAULT 1,
  `location_id` int(11) DEFAULT NULL,
  `location_name` varchar(50) DEFAULT NULL,
  `paid_to_view` int(11) NOT NULL DEFAULT 0,
  `amount_to_view` decimal(10,2) NOT NULL DEFAULT 0.00,
  `authorization_code` varchar(10) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `alt_note_id` int(11) DEFAULT NULL,
  `clinical_parameters` text DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `patient_id` (`patient_id`,`service_id`,`service`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=695666 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `notes_history`
--

DROP TABLE IF EXISTS `notes_history`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `notes_history` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `note_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `created_by` int(11) NOT NULL,
  `note` text NOT NULL,
  PRIMARY KEY (`id`),
  KEY `note_id` (`note_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=36486 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `notes_imp`
--

DROP TABLE IF EXISTS `notes_imp`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `notes_imp` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `patient_phone` varchar(15) DEFAULT NULL,
  `service_id` int(11) NOT NULL,
  `service` varchar(20) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `date_modified` timestamp NULL DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `note` text NOT NULL,
  `note_type` varchar(30) DEFAULT NULL,
  `note_option_type` varchar(100) DEFAULT NULL,
  `location` tinyint(4) NOT NULL DEFAULT 1,
  `location_id` int(11) DEFAULT NULL,
  `location_name` varchar(50) DEFAULT NULL,
  `paid_to_view` int(11) NOT NULL DEFAULT 0,
  `amount_to_view` decimal(10,2) NOT NULL DEFAULT 0.00,
  `authorization_code` varchar(10) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `alt_note_id` int(11) DEFAULT NULL,
  `clinical_parameters` text DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `patient_id` (`patient_id`,`service_id`,`service`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=695650 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `notesv2_audio_notes`
--

DROP TABLE IF EXISTS `notesv2_audio_notes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `notesv2_audio_notes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `url` varchar(255) NOT NULL,
  `transcription` text DEFAULT NULL,
  `report` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `notev2_menu_items`
--

DROP TABLE IF EXISTS `notev2_menu_items`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `notev2_menu_items` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `category` varchar(100) NOT NULL,
  `item` varchar(100) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=25 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `notifications`
--

DROP TABLE IF EXISTS `notifications`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `notifications` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `user_id` int(11) NOT NULL,
  `title` varchar(50) DEFAULT NULL,
  `message` mediumtext NOT NULL,
  `message_type` varchar(15) NOT NULL,
  `datecreated` timestamp NOT NULL DEFAULT current_timestamp(),
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`id`),
  KEY `user_id` (`user_id`,`message_type`,`status`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=491565 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `nurse_notes`
--

DROP TABLE IF EXISTS `nurse_notes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `nurse_notes` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `conducted_on` datetime DEFAULT NULL,
  `patient_room` varchar(20) DEFAULT NULL,
  `completed_on` datetime DEFAULT NULL,
  `diagnosis` varchar(50) DEFAULT NULL,
  `allergies` text DEFAULT NULL,
  `patient_medical_history` text DEFAULT NULL,
  `code_status` varchar(15) DEFAULT NULL,
  `pain` varchar(100) DEFAULT NULL,
  `blood_sugar` varchar(20) DEFAULT NULL,
  `dispensed_medication` varchar(255) DEFAULT NULL,
  `med_pass_timing` varchar(20) DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6717 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `optometry_external_exams`
--

DROP TABLE IF EXISTS `optometry_external_exams`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `optometry_external_exams` (
  `external_exam_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `cornea_lid_conj` varchar(30) DEFAULT NULL,
  `ant_cham_iris` varchar(25) DEFAULT NULL,
  `lens` varchar(25) DEFAULT NULL,
  `od` varchar(50) DEFAULT NULL,
  `os` varchar(50) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`external_exam_id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `optometry_internal_exams`
--

DROP TABLE IF EXISTS `optometry_internal_exams`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `optometry_internal_exams` (
  `internal_exam_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `lens` varchar(255) DEFAULT NULL,
  `vitreous` varchar(255) DEFAULT NULL,
  `disc` varchar(255) DEFAULT NULL,
  `cd_ratio` varchar(255) DEFAULT NULL,
  `va_ratio` varchar(20) DEFAULT NULL,
  `vein_pulsation` varchar(20) DEFAULT NULL,
  `macula` varchar(20) DEFAULT NULL,
  `macular_reflex` varchar(20) DEFAULT NULL,
  `background` varchar(255) DEFAULT NULL,
  `od` varchar(20) DEFAULT NULL,
  `os` varchar(20) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`internal_exam_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `optometry_preliminary_exams`
--

DROP TABLE IF EXISTS `optometry_preliminary_exams`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `optometry_preliminary_exams` (
  `preliminary_exam_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `unaided_dist_od` varchar(10) DEFAULT NULL,
  `unaided_dist_os` varchar(10) DEFAULT NULL,
  `unaided_dist_ou` varchar(10) DEFAULT NULL,
  `unaided_near_odn` varchar(10) DEFAULT NULL,
  `unaided_near_osn` varchar(10) DEFAULT NULL,
  `unaided_near_oun` varchar(10) DEFAULT NULL,
  `presrx_dist_od` varchar(10) DEFAULT NULL,
  `presrx_dist_os` varchar(10) DEFAULT NULL,
  `presrx_dist_ou` varchar(10) DEFAULT NULL,
  `presrx_near_odn` varchar(5) DEFAULT NULL,
  `presrx_near_osn` varchar(5) DEFAULT NULL,
  `presrx_near_oun` varchar(5) DEFAULT NULL,
  `cover_test_unilateral` varchar(20) DEFAULT NULL,
  `cover_test_alternating` varchar(20) DEFAULT NULL,
  `pupil_size` varchar(10) DEFAULT NULL,
  `motility` varchar(20) DEFAULT NULL,
  `confrontations` varchar(25) DEFAULT NULL,
  `central_fields` varchar(25) DEFAULT NULL,
  `iopr` varchar(10) DEFAULT NULL,
  `iopl` varchar(10) DEFAULT NULL,
  `ioptime` varchar(10) DEFAULT NULL,
  `iopbp` varchar(10) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`preliminary_exam_id`)
) ENGINE=InnoDB AUTO_INCREMENT=9 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `optometry_refractions`
--

DROP TABLE IF EXISTS `optometry_refractions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `optometry_refractions` (
  `refraction_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `staticret_dist_od` varchar(10) DEFAULT NULL,
  `staticret_dist_os` varchar(10) DEFAULT NULL,
  `bvasubj_dist_od` varchar(10) DEFAULT NULL,
  `bvasubj_dist_os` varchar(10) DEFAULT NULL,
  `acuity_dist_od` varchar(10) DEFAULT NULL,
  `acuity_dist_os` varchar(10) DEFAULT NULL,
  `acuity_dist_ou` varchar(10) DEFAULT NULL,
  `dyn_ret_od` varchar(10) DEFAULT NULL,
  `dyn_ret_os` varchar(10) DEFAULT NULL,
  `bvasubj_near_od` varchar(10) DEFAULT NULL,
  `bvasubj_near_os` varchar(10) DEFAULT NULL,
  `acuity_near_odn` varchar(10) DEFAULT NULL,
  `acuity_near_osn` varchar(10) DEFAULT NULL,
  `acuity_near_oun` varchar(10) DEFAULT NULL,
  `auto_refraction_od` varchar(20) DEFAULT NULL,
  `auto_refraction_os` varchar(20) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`refraction_id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `pages`
--

DROP TABLE IF EXISTS `pages`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `pages` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `title` varchar(100) DEFAULT NULL,
  `pagetype` tinyint(4) NOT NULL DEFAULT 0,
  `content` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `patient_triage_reports`
--

DROP TABLE IF EXISTS `patient_triage_reports`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `patient_triage_reports` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) DEFAULT NULL,
  `patient_id` varchar(36) DEFAULT NULL,
  `patient_name` varchar(255) NOT NULL,
  `patient_tag_id` varchar(50) NOT NULL,
  `report_data` longtext CHARACTER SET utf8mb4 COLLATE utf8mb4_bin DEFAULT NULL CHECK (json_valid(`report_data`)),
  `pdf_base64` longtext DEFAULT NULL,
  `esi_score` tinyint(3) unsigned DEFAULT NULL,
  `summary` text DEFAULT NULL,
  `timestamp` datetime(3) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `patients`
--

DROP TABLE IF EXISTS `patients`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `patients` (
  `patient_id` int(10) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `hospitalno` varchar(30) DEFAULT NULL,
  `login_id` int(11) DEFAULT NULL,
  `account_id` int(11) DEFAULT NULL,
  `patient_type` tinyint(4) NOT NULL DEFAULT 1,
  `card_type` varchar(30) NOT NULL DEFAULT 'personal',
  `family_id` int(11) DEFAULT NULL,
  `family_relationship` varchar(25) DEFAULT NULL,
  `patient_details` text DEFAULT NULL,
  `bloodType` varchar(5) DEFAULT NULL,
  `genoType` varchar(5) DEFAULT NULL,
  `allergies` text DEFAULT NULL,
  `status` varchar(20) NOT NULL DEFAULT 'ok',
  `antenatal_status` tinyint(4) NOT NULL DEFAULT 0,
  `service_id` int(11) DEFAULT NULL,
  `service_name` varchar(50) DEFAULT NULL,
  `service_location` varchar(50) DEFAULT NULL,
  `service_location_description` varchar(100) DEFAULT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `consultant` int(11) DEFAULT NULL,
  `nhs` varchar(50) DEFAULT NULL,
  `sponsor` varchar(40) NOT NULL DEFAULT 'Self Sponsored',
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `hmo_patient_id` varchar(40) DEFAULT NULL,
  PRIMARY KEY (`patient_id`),
  KEY `user_type` (`patient_type`),
  KEY `card_type` (`card_type`),
  KEY `family_id` (`family_id`),
  KEY `consultant` (`consultant`),
  KEY `account_id` (`account_id`),
  KEY `billing_group` (`billing_group`),
  KEY `facility_id` (`facility_id`),
  KEY `login_id` (`login_id`)
) ENGINE=InnoDB AUTO_INCREMENT=99414 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `patients_imp`
--

DROP TABLE IF EXISTS `patients_imp`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `patients_imp` (
  `patient_id` int(10) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `hospitalno` varchar(30) DEFAULT NULL,
  `login_id` int(11) DEFAULT NULL,
  `account_id` int(11) DEFAULT NULL,
  `patient_type` tinyint(4) NOT NULL DEFAULT 1,
  `card_type` varchar(30) NOT NULL DEFAULT 'personal',
  `family_id` int(11) DEFAULT NULL,
  `family_relationship` varchar(25) DEFAULT NULL,
  `patient_details` text DEFAULT NULL,
  `bloodType` varchar(5) DEFAULT NULL,
  `genoType` varchar(5) DEFAULT NULL,
  `allergies` text DEFAULT NULL,
  `status` varchar(20) NOT NULL DEFAULT 'ok',
  `antenatal_status` tinyint(4) NOT NULL DEFAULT 0,
  `service_id` int(11) DEFAULT NULL,
  `service_name` varchar(50) DEFAULT NULL,
  `service_location` varchar(50) DEFAULT NULL,
  `service_location_description` varchar(100) DEFAULT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `consultant` int(11) DEFAULT NULL,
  `nhs` varchar(50) DEFAULT NULL,
  `sponsor` varchar(40) NOT NULL DEFAULT 'Self Sponsored',
  `billing_group` int(11) NOT NULL DEFAULT 1,
  `hmo_patient_id` varchar(40) DEFAULT NULL,
  PRIMARY KEY (`patient_id`),
  KEY `user_type` (`patient_type`),
  KEY `card_type` (`card_type`),
  KEY `family_id` (`family_id`),
  KEY `consultant` (`consultant`),
  KEY `account_id` (`account_id`),
  KEY `billing_group` (`billing_group`),
  KEY `facility_id` (`facility_id`),
  KEY `login_id` (`login_id`)
) ENGINE=InnoDB AUTO_INCREMENT=72410 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `payments`
--

DROP TABLE IF EXISTS `payments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `payments` (
  `customerNumber` int(11) NOT NULL,
  `checkNumber` varchar(50) NOT NULL,
  `paymentDate` date NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  PRIMARY KEY (`customerNumber`,`checkNumber`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `personal_healthcare_wallet`
--

DROP TABLE IF EXISTS `personal_healthcare_wallet`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `personal_healthcare_wallet` (
  `phw_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `uhi` varchar(15) DEFAULT NULL,
  `height` varchar(7) DEFAULT NULL,
  `has_hypertension` varchar(1) NOT NULL DEFAULT 'N',
  `has_depression` varchar(1) NOT NULL DEFAULT 'N',
  `has_diabetes` varchar(1) NOT NULL DEFAULT 'N',
  `had_hypertension` varchar(1) NOT NULL DEFAULT 'N',
  `had_depression` varchar(1) NOT NULL DEFAULT 'N',
  `had_diabetes` varchar(1) NOT NULL DEFAULT 'N',
  `has_hiv` varchar(1) NOT NULL DEFAULT 'N',
  `has_asthma` varchar(1) NOT NULL DEFAULT 'N',
  `is_sicklecell` varchar(1) NOT NULL DEFAULT 'N',
  `last_doctors_remark` text DEFAULT NULL,
  `date_modified` datetime DEFAULT NULL,
  PRIMARY KEY (`phw_id`)
) ENGINE=InnoDB AUTO_INCREMENT=164 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `posts`
--

DROP TABLE IF EXISTS `posts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `posts` (
  `post_id` int(11) NOT NULL AUTO_INCREMENT,
  `user_id` varchar(20) DEFAULT NULL,
  `title` varchar(250) DEFAULT NULL,
  `category_id` int(11) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `tags` varchar(100) DEFAULT NULL,
  `post_type` tinyint(4) NOT NULL DEFAULT 1,
  `featured` tinyint(4) NOT NULL DEFAULT 0,
  `featuredimage` varchar(250) DEFAULT NULL,
  `media_url` varchar(150) DEFAULT NULL,
  `post_link` varchar(150) DEFAULT NULL,
  `videocode` text DEFAULT NULL,
  `images` text DEFAULT NULL,
  `rating` tinyint(4) DEFAULT NULL,
  `hits` int(11) NOT NULL DEFAULT 0,
  `show_in_blog` tinyint(4) NOT NULL DEFAULT 0,
  `date_published` varchar(15) DEFAULT NULL,
  `date_created` timestamp NULL DEFAULT current_timestamp(),
  `status` tinyint(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`post_id`),
  KEY `artistname` (`title`),
  KEY `tracktitle` (`title`),
  KEY `category_id` (`category_id`),
  KEY `tags` (`tags`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `qms_queue`
--

DROP TABLE IF EXISTS `qms_queue`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `qms_queue` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) DEFAULT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `tagno` varchar(3) DEFAULT NULL,
  `tag_type` varchar(3) DEFAULT 'NP',
  `dept` varchar(30) DEFAULT NULL,
  `status` int(1) DEFAULT NULL,
  `is_a_visitor` tinyint(4) NOT NULL DEFAULT 0,
  `callout_time` datetime DEFAULT NULL,
  `staff_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=39623 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `qms_tickets`
--

DROP TABLE IF EXISTS `qms_tickets`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `qms_tickets` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `ticket_number` int(11) NOT NULL,
  `ticket_type` varchar(3) DEFAULT 'NP',
  `ticket_time` varchar(50) NOT NULL,
  `status` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=27936 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `quanta_document_categories`
--

DROP TABLE IF EXISTS `quanta_document_categories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `quanta_document_categories` (
  `category_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`category_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `quanta_documents_repo`
--

DROP TABLE IF EXISTS `quanta_documents_repo`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `quanta_documents_repo` (
  `document_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `category` int(11) NOT NULL DEFAULT 0,
  `title` varchar(100) NOT NULL,
  `description` text DEFAULT NULL,
  `path` varchar(255) NOT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `last_modified` datetime DEFAULT NULL,
  `number_of_edits` int(11) NOT NULL DEFAULT 1,
  `doc_owner` int(11) DEFAULT NULL,
  `document_type` varchar(5) NOT NULL,
  `patient_id` int(11) DEFAULT NULL,
  `patient_name` varchar(50) DEFAULT NULL,
  `file_size` decimal(12,2) NOT NULL,
  `share_permissions` text DEFAULT NULL,
  `share_groups` text DEFAULT NULL,
  `share_depts` text DEFAULT NULL,
  `file_name` varchar(255) NOT NULL,
  `is_image` tinyint(4) DEFAULT NULL,
  `image_width` int(11) DEFAULT NULL,
  `image_height` int(11) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`document_id`)
) ENGINE=InnoDB AUTO_INCREMENT=30 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `questions_for_medic`
--

DROP TABLE IF EXISTS `questions_for_medic`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `questions_for_medic` (
  `question_id` int(11) NOT NULL AUTO_INCREMENT,
  `patient_id` int(11) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `question` text NOT NULL,
  `answer` text DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`question_id`),
  KEY `patient_id` (`patient_id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `records_blood_transfusion_consents`
--

DROP TABLE IF EXISTS `records_blood_transfusion_consents`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `records_blood_transfusion_consents` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) NOT NULL,
  `doctor_id` int(11) DEFAULT NULL,
  `doctor_name` varchar(100) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `my_own_blood` tinyint(4) NOT NULL DEFAULT 0,
  `red_cell_products` tinyint(4) NOT NULL DEFAULT 0,
  `platelet_products` tinyint(4) NOT NULL DEFAULT 0,
  `from_plasma` tinyint(4) NOT NULL DEFAULT 0,
  `other_blood` tinyint(4) NOT NULL DEFAULT 0,
  `blood_amount` decimal(8,2) DEFAULT NULL,
  `patient_address_accept` varchar(100) DEFAULT NULL,
  `date_of_agreement` datetime DEFAULT NULL,
  `patient_name_accept` varchar(50) DEFAULT NULL,
  `representative_name_accept` varchar(50) DEFAULT NULL,
  `relationship_to_patient_accept` varchar(20) DEFAULT NULL,
  `representative_address_accept` varchar(100) DEFAULT NULL,
  `date_of_refusal` datetime DEFAULT NULL,
  `patient_name_refuse` varchar(50) DEFAULT NULL,
  `date_of_explanation1` datetime DEFAULT NULL,
  `department1` varchar(25) DEFAULT NULL,
  `attending_doctor1` varchar(50) DEFAULT NULL,
  `date_of_explanation2` datetime DEFAULT NULL,
  `department2` varchar(25) DEFAULT NULL,
  `attending_doctor2` varchar(50) DEFAULT NULL,
  `signed` tinyint(4) NOT NULL DEFAULT 0,
  `signed_figerprint` varchar(255) DEFAULT NULL,
  `parent_id` int(11) DEFAULT NULL,
  `parent_name` varchar(50) DEFAULT NULL,
  `parent_phone` varchar(15) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `records_consent_forms`
--

DROP TABLE IF EXISTS `records_consent_forms`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `records_consent_forms` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `doctor_name` varchar(100) NOT NULL,
  `surgery_date` datetime DEFAULT NULL,
  `surgery_description` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `signed` tinyint(4) NOT NULL DEFAULT 0,
  `signed_figerprint` varchar(255) DEFAULT NULL,
  `parent_id` int(11) DEFAULT NULL,
  `parent_name` varchar(50) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `records_dama_forms`
--

DROP TABLE IF EXISTS `records_dama_forms`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `records_dama_forms` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `doctor_name` varchar(100) NOT NULL,
  `dama_date` datetime DEFAULT NULL,
  `note` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `signed` tinyint(4) NOT NULL DEFAULT 0,
  `signed_figerprint` varchar(255) DEFAULT NULL,
  `parent_id` int(11) DEFAULT NULL,
  `parent_name` varchar(50) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `death` varchar(12) NOT NULL DEFAULT 'No',
  `additional_pain` varchar(12) NOT NULL DEFAULT 'No',
  `unborn_fetus` varchar(12) NOT NULL DEFAULT 'No',
  `permanent_disability` varchar(12) NOT NULL DEFAULT 'No',
  `other_risks` text DEFAULT NULL,
  `further_testing` varchar(12) NOT NULL DEFAULT 'No',
  `radiological_imaging` varchar(12) NOT NULL DEFAULT 'No',
  `catscan` varchar(12) NOT NULL DEFAULT 'No',
  `xrays` varchar(12) NOT NULL DEFAULT 'No',
  `ultrasound` varchar(12) NOT NULL DEFAULT 'No',
  `other_benefits` text DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `records_emergency_consents`
--

DROP TABLE IF EXISTS `records_emergency_consents`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `records_emergency_consents` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `patient_name` varchar(100) NOT NULL,
  `doctor_id` int(11) NOT NULL,
  `doctor_name` varchar(100) NOT NULL,
  `doctor_address` varchar(100) DEFAULT NULL,
  `doctor_phone` varchar(15) DEFAULT NULL,
  `preffered_hospital` varchar(100) DEFAULT NULL,
  `allergies` varchar(255) DEFAULT NULL,
  `form_date` datetime DEFAULT NULL,
  `authorized_guardian` varchar(100) DEFAULT NULL,
  `dependants_list` text DEFAULT NULL,
  `parent_contact` varchar(255) DEFAULT NULL,
  `other_contacts` text DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `signed` tinyint(4) NOT NULL DEFAULT 0,
  `signed_figerprint` varchar(255) DEFAULT NULL,
  `parent_id` int(11) DEFAULT NULL,
  `parent_name` varchar(50) DEFAULT NULL,
  `parent_phone` varchar(15) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_account_types`
--

DROP TABLE IF EXISTS `softcoin_account_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_account_types` (
  `id` tinyint(4) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `category` varchar(12) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `name` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=17 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_accounts`
--

DROP TABLE IF EXISTS `softcoin_accounts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_accounts` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(100) NOT NULL,
  `login_id` int(11) DEFAULT NULL,
  `user_account_id` int(11) DEFAULT NULL,
  `user_account_type` tinyint(4) DEFAULT NULL,
  `types_id` tinyint(4) NOT NULL,
  `parent_id` int(11) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `date_created` datetime NOT NULL,
  `updated_by` int(11) DEFAULT NULL,
  `last_update` datetime DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `name` (`name`),
  KEY `facility_id` (`facility_id`),
  KEY `login_id` (`login_id`)
) ENGINE=InnoDB AUTO_INCREMENT=4356 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_action_frequency`
--

DROP TABLE IF EXISTS `softcoin_action_frequency`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_action_frequency` (
  `frequency_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`frequency_id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_asset_types`
--

DROP TABLE IF EXISTS `softcoin_asset_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_asset_types` (
  `id` tinyint(4) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_bank_transactions`
--

DROP TABLE IF EXISTS `softcoin_bank_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_bank_transactions` (
  `trans_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `transaction_date` timestamp NOT NULL DEFAULT current_timestamp(),
  `amount` decimal(15,2) NOT NULL,
  `description` text NOT NULL,
  `currency` varchar(25) NOT NULL DEFAULT 'Naira',
  `trans_type` varchar(12) NOT NULL,
  `transaction_by` int(11) NOT NULL,
  `bank_officer` varchar(50) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'complete',
  PRIMARY KEY (`trans_id`),
  KEY `transaction_date` (`transaction_date`,`transaction_by`),
  KEY `trans_type` (`trans_type`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_banks`
--

DROP TABLE IF EXISTS `softcoin_banks`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_banks` (
  `bank_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `name` varchar(100) NOT NULL,
  `address` varchar(100) NOT NULL,
  `account_manager` varchar(50) NOT NULL,
  `account_manager_phone` varchar(16) NOT NULL,
  `account_manager_email` varchar(50) DEFAULT NULL,
  `current_balance` decimal(15,2) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'active',
  PRIMARY KEY (`bank_id`),
  UNIQUE KEY `name` (`name`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=3 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_billing_groups`
--

DROP TABLE IF EXISTS `softcoin_billing_groups`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_billing_groups` (
  `group_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `group_name` varchar(255) NOT NULL,
  `description` text NOT NULL,
  `address` varchar(100) DEFAULT NULL,
  `address2` varchar(50) DEFAULT NULL,
  `phone` varchar(15) DEFAULT NULL,
  `email` varchar(50) DEFAULT NULL,
  `method` tinyint(4) NOT NULL DEFAULT 1,
  `value` decimal(8,2) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 0,
  `ignore_quantity` tinyint(4) NOT NULL DEFAULT 1,
  `nhis_name` varchar(255) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`group_id`)
) ENGINE=InnoDB AUTO_INCREMENT=80 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_config`
--

DROP TABLE IF EXISTS `softcoin_config`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_config` (
  `key` varchar(255) NOT NULL,
  `value` text NOT NULL,
  PRIMARY KEY (`key`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_customers`
--

DROP TABLE IF EXISTS `softcoin_customers`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_customers` (
  `customer_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `customer_name` varchar(255) NOT NULL,
  `customer_email` varchar(255) DEFAULT NULL,
  `customer_phone` varchar(30) NOT NULL,
  `bday` int(11) DEFAULT NULL,
  `bmonth` int(11) DEFAULT NULL,
  `dob` date DEFAULT NULL,
  `salesRepEmployeeNumber` int(11) DEFAULT NULL,
  `creditLimit` decimal(10,2) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`customer_id`),
  KEY `salesRepEmployeeNumber` (`salesRepEmployeeNumber`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=15 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_dept`
--

DROP TABLE IF EXISTS `softcoin_dept`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_dept` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(50) NOT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `dept_head` int(11) DEFAULT NULL,
  `qms_name` varchar(30) DEFAULT NULL,
  PRIMARY KEY (`id`),
  UNIQUE KEY `name` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=82 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_fiscalyear`
--

DROP TABLE IF EXISTS `softcoin_fiscalyear`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_fiscalyear` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(16) NOT NULL,
  `date_from` date NOT NULL,
  `date_to` date NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_hr_data`
--

DROP TABLE IF EXISTS `softcoin_hr_data`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_hr_data` (
  `hr_id` int(11) NOT NULL AUTO_INCREMENT,
  `staff_id` int(11) NOT NULL,
  `date_employed` date NOT NULL,
  `hourly_rate` decimal(10,2) DEFAULT NULL,
  `monthly_rate` decimal(10,2) NOT NULL,
  `annual_rate` decimal(10,2) DEFAULT NULL,
  `terms_and_conditiond` text DEFAULT NULL,
  `referees` text DEFAULT NULL,
  `dept_id` tinyint(4) NOT NULL,
  `qualifications` text DEFAULT NULL,
  `position_id` tinyint(4) NOT NULL,
  `awards` text DEFAULT NULL,
  `status` varchar(12) NOT NULL DEFAULT 'active',
  PRIMARY KEY (`hr_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory`
--

DROP TABLE IF EXISTS `softcoin_inventory`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=39125 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_11th_june_2024`
--

DROP TABLE IF EXISTS `softcoin_inventory_11th_june_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_11th_june_2024` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=33190 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_11th_oct_2024`
--

DROP TABLE IF EXISTS `softcoin_inventory_11th_oct_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_11th_oct_2024` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=38127 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_17th_march_2024`
--

DROP TABLE IF EXISTS `softcoin_inventory_17th_march_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_17th_march_2024` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=31774 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_17th_march_2024_emenike`
--

DROP TABLE IF EXISTS `softcoin_inventory_17th_march_2024_emenike`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_17th_march_2024_emenike` (
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_17th_march_2024_keep`
--

DROP TABLE IF EXISTS `softcoin_inventory_17th_march_2024_keep`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_17th_march_2024_keep` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=31774 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_1st_aug_2024`
--

DROP TABLE IF EXISTS `softcoin_inventory_1st_aug_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_1st_aug_2024` (
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_1st_aug_2024v2`
--

DROP TABLE IF EXISTS `softcoin_inventory_1st_aug_2024v2`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_1st_aug_2024v2` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=35056 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_2nd_april_2024_emenike`
--

DROP TABLE IF EXISTS `softcoin_inventory_2nd_april_2024_emenike`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_2nd_april_2024_emenike` (
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` int(11) NOT NULL DEFAULT 63,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_2nd_april_2024_keep`
--

DROP TABLE IF EXISTS `softcoin_inventory_2nd_april_2024_keep`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_2nd_april_2024_keep` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=32366 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_adjustments`
--

DROP TABLE IF EXISTS `softcoin_inventory_adjustments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_adjustments` (
  `adjust_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `vendor_id` int(11) DEFAULT NULL,
  `inventory_id` int(11) DEFAULT NULL,
  `itemCode` varchar(15) NOT NULL,
  `ItemName` varchar(100) DEFAULT NULL,
  `UOM` varchar(15) DEFAULT NULL,
  `quantity` int(11) NOT NULL,
  `cost_price` decimal(10,2) NOT NULL DEFAULT 0.00,
  `total_amount` decimal(15,2) DEFAULT NULL,
  `date_posted` timestamp NOT NULL DEFAULT current_timestamp(),
  `posted_by` int(11) NOT NULL,
  `posting_type` varchar(12) NOT NULL DEFAULT 'increment',
  `note` text DEFAULT NULL,
  `expiry_date` date DEFAULT NULL,
  `batch_no` varchar(20) DEFAULT NULL,
  `reference_number` varchar(15) DEFAULT NULL,
  PRIMARY KEY (`adjust_id`),
  KEY `facility_id` (`facility_id`),
  KEY `inventory_id` (`inventory_id`)
) ENGINE=InnoDB AUTO_INCREMENT=10554 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_backup_19th_february_2024`
--

DROP TABLE IF EXISTS `softcoin_inventory_backup_19th_february_2024`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_backup_19th_february_2024` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=31705 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_categories`
--

DROP TABLE IF EXISTS `softcoin_inventory_categories`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_categories` (
  `category_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `itemCategory` varchar(50) NOT NULL,
  `textDescription` varchar(4000) DEFAULT NULL,
  `htmlDescription` mediumtext DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `image` mediumblob DEFAULT NULL,
  PRIMARY KEY (`category_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=9 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_old_keep`
--

DROP TABLE IF EXISTS `softcoin_inventory_old_keep`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_old_keep` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `category_id` int(11) DEFAULT NULL,
  `dosage_form_id` int(11) DEFAULT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `strength` varchar(50) DEFAULT NULL,
  `presentation` varchar(50) DEFAULT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `quantityInStockTwo` int(11) NOT NULL DEFAULT 0,
  `quantityInStockThree` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFour` int(11) NOT NULL DEFAULT 0,
  `quantityInStockFive` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSix` int(11) NOT NULL DEFAULT 0,
  `quantityInStockSeven` int(11) NOT NULL DEFAULT 0,
  `quantityInStockEight` int(11) NOT NULL DEFAULT 0,
  `quantityInStockNine` int(11) NOT NULL DEFAULT 0,
  `quantityInStockTen` int(11) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFour` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceFive` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSix` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceSeven` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceEight` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceNine` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTen` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  `outletOne` tinyint(4) NOT NULL DEFAULT 1,
  `outletTwo` tinyint(4) NOT NULL DEFAULT 1,
  `outletThree` tinyint(4) NOT NULL DEFAULT 1,
  `outletFour` tinyint(4) NOT NULL DEFAULT 1,
  `outletFive` tinyint(4) NOT NULL DEFAULT 1,
  `exp_date` varchar(10) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`),
  KEY `itemCode` (`itemCode`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=32366 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_inventory_transfers`
--

DROP TABLE IF EXISTS `softcoin_inventory_transfers`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_inventory_transfers` (
  `transfer_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `source_item_id` int(11) NOT NULL,
  `source_item_name` varchar(255) DEFAULT NULL,
  `dest_item_id` int(11) NOT NULL,
  `source_outlet_id` int(11) NOT NULL,
  `source_outlet_name` varchar(50) DEFAULT NULL,
  `dest_outlet_id` int(11) NOT NULL,
  `dest_outlet_name` varchar(50) DEFAULT NULL,
  `quantity` int(11) NOT NULL,
  `old_quantity` decimal(15,2) DEFAULT NULL,
  `new_quantity` decimal(15,2) DEFAULT NULL,
  `cost_price` decimal(15,2) DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  `items_received` tinyint(4) DEFAULT NULL,
  `received_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`transfer_id`)
) ENGINE=InnoDB AUTO_INCREMENT=28146 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_journal`
--

DROP TABLE IF EXISTS `softcoin_journal`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_journal` (
  `journal_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `account_id` int(11) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `amount` decimal(18,2) NOT NULL DEFAULT 0.00,
  `trans_ref` varchar(255) NOT NULL,
  `user_id` int(11) NOT NULL,
  `customer_id` int(11) DEFAULT NULL,
  `trans_date` timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  `account_period` varchar(10) DEFAULT NULL,
  `journal_type` tinyint(4) DEFAULT NULL,
  `document_type` tinyint(4) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'complete',
  PRIMARY KEY (`journal_id`),
  KEY `customer_id` (`customer_id`),
  KEY `account_code` (`account_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=231388 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_journal_details`
--

DROP TABLE IF EXISTS `softcoin_journal_details`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_journal_details` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `trans_ref` varchar(40) NOT NULL,
  `itemCode` varchar(20) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `quantity` int(11) NOT NULL,
  `price` decimal(10,2) NOT NULL,
  `journal_id` int(6) NOT NULL,
  `posting_account_id` int(11) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `productCode` (`itemCode`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=231391 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_journal_document_types`
--

DROP TABLE IF EXISTS `softcoin_journal_document_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_journal_document_types` (
  `id` tinyint(4) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `journal_type` tinyint(4) NOT NULL,
  `default_account` int(11) NOT NULL,
  `posting_type` varchar(2) NOT NULL DEFAULT 'DB',
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=16 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_journal_types`
--

DROP TABLE IF EXISTS `softcoin_journal_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_journal_types` (
  `id` tinyint(4) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` varchar(100) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_ledger_entries`
--

DROP TABLE IF EXISTS `softcoin_ledger_entries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_ledger_entries` (
  `trans_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `journal_id` int(11) NOT NULL,
  `trans_ref` varchar(50) NOT NULL,
  `account_id` int(11) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `amount` decimal(18,2) NOT NULL DEFAULT 0.00,
  `user_id` int(11) NOT NULL,
  `transaction_type` varchar(1) DEFAULT NULL,
  `trans_type` varchar(10) DEFAULT NULL,
  `trans_date` timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  `status` varchar(255) NOT NULL DEFAULT 'Pending',
  `account_period` varchar(10) DEFAULT NULL,
  `asset_type` smallint(6) DEFAULT NULL,
  PRIMARY KEY (`trans_id`),
  KEY `account_code` (`account_id`),
  KEY `header_id` (`journal_id`),
  KEY `fiscal_year` (`account_period`),
  KEY `asset_type` (`asset_type`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=418155 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_main_store`
--

DROP TABLE IF EXISTS `softcoin_main_store`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_main_store` (
  `inventory_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 1,
  `isdrug` tinyint(4) NOT NULL DEFAULT 1,
  `itemCode` varchar(255) NOT NULL,
  `itemName` varchar(255) NOT NULL,
  `itemCategory` varchar(50) NOT NULL,
  `itemScale` varchar(10) DEFAULT NULL,
  `itemVendor` varchar(255) DEFAULT NULL,
  `description` text NOT NULL,
  `quantityInStock` smallint(6) NOT NULL DEFAULT 0,
  `reorder_level` smallint(6) NOT NULL DEFAULT 10,
  `buyPrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePrice` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceTwo` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceThree` decimal(10,2) NOT NULL DEFAULT 0.00,
  `salePriceN` decimal(10,2) NOT NULL DEFAULT 0.00,
  `account_id` int(11) DEFAULT 3,
  `expiry_date` date DEFAULT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `barcode` varchar(255) DEFAULT '',
  `MSRP` decimal(10,2) DEFAULT NULL,
  `unit` varchar(20) DEFAULT NULL,
  `billing_group` smallint(6) NOT NULL DEFAULT 1,
  `drug_codes` varchar(15) DEFAULT NULL,
  `comment` varchar(255) DEFAULT NULL,
  PRIMARY KEY (`inventory_id`) USING BTREE,
  UNIQUE KEY `itemCode` (`itemCode`) USING BTREE,
  KEY `productLine` (`itemCategory`),
  KEY `account_id` (`account_id`),
  KEY `expiry_date` (`expiry_date`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=10943 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_orderdetails`
--

DROP TABLE IF EXISTS `softcoin_orderdetails`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_orderdetails` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `customer_id` int(11) NOT NULL,
  `orderNumber` int(11) NOT NULL,
  `trans_ref` varchar(15) DEFAULT NULL,
  `inventory_id` int(11) DEFAULT NULL,
  `itemCode` varchar(255) NOT NULL,
  `category` varchar(50) DEFAULT NULL,
  `description` varchar(255) DEFAULT NULL,
  `quantityOrdered` int(11) NOT NULL,
  `priceEach` decimal(10,2) NOT NULL,
  `orderLineNumber` smallint(6) NOT NULL,
  `posted_from` tinyint(4) NOT NULL DEFAULT 0,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  `outlet_id` tinyint(4) DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`),
  KEY `productCode` (`itemCode`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=544589 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_orderdetails_onhold`
--

DROP TABLE IF EXISTS `softcoin_orderdetails_onhold`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_orderdetails_onhold` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `orderNumber` int(11) NOT NULL,
  `inventory_id` int(11) NOT NULL,
  `itemCode` varchar(15) NOT NULL,
  `quantityOrdered` int(11) NOT NULL,
  `priceEach` decimal(10,2) NOT NULL,
  `orderLineNumber` smallint(6) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `productCode` (`itemCode`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=251 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_orders`
--

DROP TABLE IF EXISTS `softcoin_orders`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_orders` (
  `order_id` int(11) NOT NULL AUTO_INCREMENT,
  `orderNumber` int(11) NOT NULL,
  `trans_ref` varchar(15) DEFAULT NULL,
  `order_ref` varchar(30) DEFAULT NULL,
  `customer_name` varchar(100) DEFAULT NULL,
  `billing_group_name` varchar(100) DEFAULT NULL,
  `orderDate` datetime NOT NULL,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `billing_group` int(11) DEFAULT NULL,
  `service_id` smallint(6) DEFAULT NULL,
  `description` varchar(100) DEFAULT NULL,
  `sales_outlet_id` int(11) DEFAULT 0,
  `requiredDate` date NOT NULL,
  `shippedDate` date DEFAULT NULL,
  `status` varchar(15) NOT NULL,
  `comments` text DEFAULT NULL,
  `customerNumber` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `discount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `tax` decimal(10,2) NOT NULL DEFAULT 0.00,
  `amount` decimal(10,2) NOT NULL,
  `paid` decimal(10,2) NOT NULL DEFAULT 0.00,
  `net_amount` decimal(10,2) DEFAULT NULL,
  `change` decimal(10,2) NOT NULL DEFAULT 0.00,
  `payment_type_id` tinyint(4) NOT NULL DEFAULT 1,
  `mode_of_payment` varchar(20) DEFAULT NULL,
  `posted_from` tinyint(4) NOT NULL DEFAULT 0,
  `inorout` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`order_id`),
  KEY `customerNumber` (`customerNumber`),
  KEY `user_id` (`user_id`),
  KEY `facility_id` (`facility_id`),
  KEY `orderNumber` (`orderNumber`) USING BTREE
) ENGINE=InnoDB AUTO_INCREMENT=417982 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_orders_onhold`
--

DROP TABLE IF EXISTS `softcoin_orders_onhold`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_orders_onhold` (
  `orderNumber` int(11) NOT NULL,
  `orderDate` datetime NOT NULL,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `requiredDate` date DEFAULT NULL,
  `shippedDate` date DEFAULT NULL,
  `status` varchar(15) NOT NULL,
  `comments` text DEFAULT NULL,
  `customerNumber` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `discount` decimal(10,2) NOT NULL DEFAULT 0.00,
  `tax` decimal(10,2) NOT NULL DEFAULT 0.00,
  `amount` decimal(10,2) NOT NULL,
  `paid` decimal(10,2) NOT NULL DEFAULT 0.00,
  `change` decimal(10,2) NOT NULL DEFAULT 0.00,
  PRIMARY KEY (`orderNumber`),
  KEY `customerNumber` (`customerNumber`),
  KEY `user_id` (`user_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_orgs`
--

DROP TABLE IF EXISTS `softcoin_orgs`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_orgs` (
  `org_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(100) NOT NULL,
  `description` text DEFAULT NULL,
  `address` varchar(100) DEFAULT NULL,
  `address2` varchar(100) DEFAULT NULL,
  `city` varchar(50) NOT NULL DEFAULT 'Lagos',
  `state` varchar(30) DEFAULT 'Lagos',
  `country` varchar(50) NOT NULL DEFAULT 'Nigeria',
  `contact_name` varchar(50) DEFAULT NULL,
  `contact_phone` varchar(20) DEFAULT NULL,
  `contact_email` varchar(50) DEFAULT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'Available',
  `rating` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`org_id`),
  UNIQUE KEY `name` (`name`),
  KEY `title` (`city`,`country`,`status`,`rating`),
  KEY `state` (`state`)
) ENGINE=InnoDB AUTO_INCREMENT=10 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_payments`
--

DROP TABLE IF EXISTS `softcoin_payments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_payments` (
  `payment_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 0,
  `customer_id` int(11) NOT NULL,
  `payment_type_id` int(11) DEFAULT NULL,
  `payment_date` datetime NOT NULL DEFAULT current_timestamp(),
  `description` varchar(100) DEFAULT NULL,
  `amount` decimal(10,2) NOT NULL,
  `trans_ref` varchar(20) DEFAULT NULL,
  `created_by` int(11) NOT NULL,
  `status` int(11) NOT NULL DEFAULT 1,
  `inorout` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`payment_id`),
  KEY `customer_id` (`customer_id`)
) ENGINE=InnoDB AUTO_INCREMENT=154899 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_period`
--

DROP TABLE IF EXISTS `softcoin_period`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_period` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `fiscalyear_id` int(11) NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salaries`
--

DROP TABLE IF EXISTS `softcoin_salaries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salaries` (
  `salary_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `staff_id` int(11) NOT NULL,
  `employee_id` varchar(20) DEFAULT NULL,
  `uhi` varchar(12) DEFAULT NULL,
  `account_id` int(11) DEFAULT NULL,
  `structure_id` int(11) DEFAULT NULL,
  `salary_type` varchar(1) NOT NULL DEFAULT '1',
  `po_number` varchar(15) DEFAULT NULL,
  `batchno` varchar(12) DEFAULT NULL,
  `name` varchar(50) DEFAULT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `period` varchar(25) NOT NULL,
  `user_id` int(11) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `note` text DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'unpaid',
  `mailing_status` varchar(10) NOT NULL DEFAULT 'pending',
  `ledger_status` varchar(10) NOT NULL DEFAULT 'pending',
  `payment_remark` varchar(20) DEFAULT '',
  `salary_amount` decimal(8,2) DEFAULT NULL,
  `year_end_bonus` decimal(8,2) DEFAULT NULL,
  `leave_allowance` decimal(8,2) DEFAULT NULL,
  `severance_benefit` decimal(8,2) DEFAULT NULL,
  `paye` decimal(10,2) NOT NULL DEFAULT 0.00,
  `ppc` decimal(10,2) NOT NULL DEFAULT 0.00,
  `nhf` decimal(10,2) NOT NULL DEFAULT 0.00,
  `staff_type` varchar(10) DEFAULT 'fixed',
  PRIMARY KEY (`salary_id`),
  KEY `staff_id` (`staff_id`,`period`),
  KEY `name` (`name`),
  KEY `account_id` (`account_id`),
  KEY `facility_id` (`facility_id`),
  KEY `month` (`month`),
  KEY `uhi` (`uhi`),
  KEY `employee_code` (`employee_id`),
  KEY `structure_id` (`structure_id`)
) ENGINE=InnoDB AUTO_INCREMENT=55 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_deduction_types`
--

DROP TABLE IF EXISTS `softcoin_salary_deduction_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_deduction_types` (
  `deduction_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`deduction_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_deductions`
--

DROP TABLE IF EXISTS `softcoin_salary_deductions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_deductions` (
  `deduction_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `staff_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `deductionid` varchar(20) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `month` tinyint(4) DEFAULT NULL,
  `year` int(11) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `frequency` varchar(15) DEFAULT NULL,
  `expiry_date` date DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`deduction_id`),
  KEY `salary_id` (`staff_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=8 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_details`
--

DROP TABLE IF EXISTS `softcoin_salary_details`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_details` (
  `salary_details_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `salary_id` int(11) NOT NULL,
  `employee_id` varchar(20) DEFAULT NULL,
  `itemname` varchar(20) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `month` tinyint(4) NOT NULL,
  `year` int(11) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `note` text DEFAULT NULL,
  PRIMARY KEY (`salary_details_id`),
  KEY `salary_id` (`salary_id`),
  KEY `facility_id` (`facility_id`),
  KEY `month` (`month`),
  KEY `employee_code` (`employee_id`)
) ENGINE=InnoDB AUTO_INCREMENT=55 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_emolument_types`
--

DROP TABLE IF EXISTS `softcoin_salary_emolument_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_emolument_types` (
  `emolument_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`emolument_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_emoluments`
--

DROP TABLE IF EXISTS `softcoin_salary_emoluments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_emoluments` (
  `emolument_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `staff_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `emolumentid` varchar(20) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `month` tinyint(4) DEFAULT NULL,
  `year` int(11) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `frequency` varchar(15) DEFAULT NULL,
  `expiry_date` date DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`emolument_id`),
  KEY `salary_id` (`staff_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_scales`
--

DROP TABLE IF EXISTS `softcoin_salary_scales`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_scales` (
  `salary_scale_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `grade_level` varchar(15) NOT NULL,
  `step` tinyint(4) NOT NULL DEFAULT 1,
  `basic_amount` decimal(10,2) NOT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `user_id` int(11) NOT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`salary_scale_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_salary_taxes`
--

DROP TABLE IF EXISTS `softcoin_salary_taxes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_salary_taxes` (
  `taxes_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `staff_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `taxid` varchar(20) NOT NULL,
  `amount` decimal(10,2) NOT NULL,
  `month` tinyint(4) DEFAULT NULL,
  `year` int(11) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `frequency` varchar(15) DEFAULT NULL,
  `expiry_date` date DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`taxes_id`),
  KEY `salary_id` (`staff_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_staff_positions`
--

DROP TABLE IF EXISTS `softcoin_staff_positions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_staff_positions` (
  `position_id` tinyint(4) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `title` varchar(50) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `hourly_rate` decimal(10,2) DEFAULT NULL,
  `monthly_rate` decimal(10,2) DEFAULT NULL,
  `yearly_rate` decimal(10,2) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`position_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_tax_apply`
--

DROP TABLE IF EXISTS `softcoin_tax_apply`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_tax_apply` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=5 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_taxes`
--

DROP TABLE IF EXISTS `softcoin_taxes`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_taxes` (
  `taxes_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `percentage` decimal(7,2) NOT NULL,
  `apply_to` tinyint(4) NOT NULL DEFAULT 0,
  PRIMARY KEY (`taxes_id`),
  KEY `name` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_transactions`
--

DROP TABLE IF EXISTS `softcoin_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_transactions` (
  `trans_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `source_document_id` int(11) DEFAULT NULL,
  `customer_or_staff_id` int(11) DEFAULT NULL,
  `transaction_date` timestamp NOT NULL DEFAULT current_timestamp() ON UPDATE current_timestamp(),
  `trans_ref` varchar(50) NOT NULL,
  `description` varchar(255) DEFAULT NULL,
  `amount` decimal(18,2) NOT NULL DEFAULT 0.00,
  `created_by` int(11) NOT NULL,
  `journal_id` int(11) DEFAULT NULL,
  `transaction_type` varchar(1) DEFAULT NULL,
  `payment_type_id` int(11) DEFAULT NULL,
  `sales_outlet_id` int(11) NOT NULL DEFAULT 0,
  `account_period` varchar(10) DEFAULT NULL,
  `invoice_id` int(11) DEFAULT 0,
  `status` varchar(255) NOT NULL DEFAULT 'Pending',
  PRIMARY KEY (`trans_id`),
  KEY `customer_id` (`customer_or_staff_id`),
  KEY `header_id` (`journal_id`),
  KEY `fiscal_year` (`account_period`),
  KEY `facility_id` (`facility_id`),
  KEY `source_document_id` (`source_document_id`)
) ENGINE=InnoDB AUTO_INCREMENT=350447 DEFAULT CHARSET=utf8 COLLATE=utf8_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_types_of_expenses`
--

DROP TABLE IF EXISTS `softcoin_types_of_expenses`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_types_of_expenses` (
  `types_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(45) DEFAULT NULL,
  PRIMARY KEY (`types_id`),
  UNIQUE KEY `name_unique` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=34 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_types_of_payments`
--

DROP TABLE IF EXISTS `softcoin_types_of_payments`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_types_of_payments` (
  `payment_type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` tinytext DEFAULT NULL,
  `service_type` tinyint(4) NOT NULL DEFAULT 0,
  `service_category` varchar(10) DEFAULT NULL,
  `account_id` int(11) DEFAULT NULL,
  PRIMARY KEY (`payment_type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=11 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_types_of_transactions`
--

DROP TABLE IF EXISTS `softcoin_types_of_transactions`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_types_of_transactions` (
  `ttypes_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` text NOT NULL,
  `income_or_expense` varchar(8) NOT NULL,
  `date_created` datetime NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL DEFAULT 1,
  PRIMARY KEY (`ttypes_id`)
) ENGINE=InnoDB AUTO_INCREMENT=7 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `softcoin_vendors`
--

DROP TABLE IF EXISTS `softcoin_vendors`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `softcoin_vendors` (
  `vendor_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `purchaseRepEmployeeNumber` int(11) DEFAULT NULL,
  `creditLimit` decimal(10,2) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) NOT NULL,
  PRIMARY KEY (`vendor_id`),
  KEY `salesRepEmployeeNumber` (`purchaseRepEmployeeNumber`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=4 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `sponsors`
--

DROP TABLE IF EXISTS `sponsors`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `sponsors` (
  `sponsor_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(20) NOT NULL,
  `description` varchar(50) DEFAULT NULL,
  PRIMARY KEY (`sponsor_id`),
  KEY `name` (`name`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `staff_schedule`
--

DROP TABLE IF EXISTS `staff_schedule`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `staff_schedule` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `staff_id` int(11) NOT NULL,
  `schedule_date` date NOT NULL,
  `schedule_shift` varchar(2) NOT NULL,
  PRIMARY KEY (`id`),
  KEY `nurses_id` (`staff_id`,`schedule_date`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=6836 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `states`
--

DROP TABLE IF EXISTS `states`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `states` (
  `state_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(100) NOT NULL,
  PRIMARY KEY (`state_id`)
) ENGINE=InnoDB AUTO_INCREMENT=38 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `subscribers`
--

DROP TABLE IF EXISTS `subscribers`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `subscribers` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `email` varchar(50) NOT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`),
  UNIQUE KEY `email` (`email`,`status`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `surgeries`
--

DROP TABLE IF EXISTS `surgeries`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `surgeries` (
  `surgery_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `surgery_type` varchar(30) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `images` text DEFAULT NULL,
  `doctor` int(30) DEFAULT 0,
  `surgery_date` datetime NOT NULL,
  `day_surgery` varchar(10) DEFAULT NULL,
  `tobe_admitted` varchar(1) DEFAULT 'Y',
  `length_of_stay` varchar(12) DEFAULT NULL,
  `time_of_surgery` datetime DEFAULT NULL,
  `anesthesia_type` varchar(15) DEFAULT NULL,
  `requested_by` varchar(50) DEFAULT NULL,
  `icd10_codes_and_description` text DEFAULT NULL,
  `cpt_code_and_description` text DEFAULT NULL,
  `special_needs` text DEFAULT NULL,
  `equipment` varchar(20) DEFAULT NULL,
  `length_of_surgery` varchar(12) DEFAULT NULL,
  `pre_certification` varchar(40) DEFAULT NULL,
  `precert_phone` varchar(12) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'pending',
  `note` text DEFAULT NULL,
  PRIMARY KEY (`surgery_id`),
  KEY `patient_id` (`patient_id`,`doctor`,`surgery_date`,`status`),
  KEY `appointment_type` (`surgery_type`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=121 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `telegram_messages`
--

DROP TABLE IF EXISTS `telegram_messages`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `telegram_messages` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `chat_id` varchar(25) DEFAULT NULL,
  `contact_name` varchar(100) DEFAULT NULL,
  `message_id` varchar(25) DEFAULT NULL,
  `from_number` varchar(15) DEFAULT NULL,
  `timestamp` timestamp NULL DEFAULT NULL,
  `message_type` varchar(7) DEFAULT NULL,
  `phone_number_id` varchar(15) DEFAULT NULL,
  `display_phone_number` varchar(15) DEFAULT NULL,
  `message` text NOT NULL,
  `created_by` int(11) DEFAULT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `modified_at` datetime DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `tokens`
--

DROP TABLE IF EXISTS `tokens`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `tokens` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `token` varchar(255) NOT NULL,
  `user_id` int(10) NOT NULL,
  `created` date NOT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=648 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `type_of_specialists`
--

DROP TABLE IF EXISTS `type_of_specialists`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `type_of_specialists` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `title` varchar(50) NOT NULL,
  `description` text DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  PRIMARY KEY (`id`),
  UNIQUE KEY `title` (`title`)
) ENGINE=InnoDB AUTO_INCREMENT=31 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `user_account_types`
--

DROP TABLE IF EXISTS `user_account_types`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `user_account_types` (
  `type_id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(15) NOT NULL,
  `description` text DEFAULT NULL,
  PRIMARY KEY (`type_id`)
) ENGINE=InnoDB AUTO_INCREMENT=6 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `user_accounts`
--

DROP TABLE IF EXISTS `user_accounts`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `user_accounts` (
  `id` int(10) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `web_id` int(11) DEFAULT NULL,
  `user_id` int(11) NOT NULL,
  `login_id` int(11) DEFAULT NULL,
  `account_id` int(11) NOT NULL,
  `salary_scale_id` tinyint(4) DEFAULT NULL,
  `user_account_type` tinyint(4) NOT NULL,
  `credentials` tinytext DEFAULT NULL,
  `profile` text DEFAULT NULL,
  `marital_status` varchar(12) DEFAULT NULL,
  `address` varchar(100) DEFAULT NULL,
  `address2` varchar(50) DEFAULT NULL,
  `city` varchar(25) DEFAULT NULL,
  `state` varchar(50) DEFAULT NULL,
  `zipCode` varchar(25) DEFAULT NULL,
  `postalCode` varchar(15) DEFAULT NULL,
  `currency` varchar(10) CHARACTER SET utf8 COLLATE utf8_general_ci NOT NULL DEFAULT '₦',
  `country` varchar(30) NOT NULL DEFAULT 'Nigeria',
  `stateoforigin` varchar(50) DEFAULT NULL,
  `lga_of_origin` varchar(70) DEFAULT NULL,
  `hometown` varchar(70) DEFAULT NULL,
  `org_id` int(11) DEFAULT NULL,
  `organisation` varchar(100) DEFAULT NULL,
  `occupation` varchar(50) DEFAULT NULL,
  `religion` varchar(20) DEFAULT NULL,
  `languages` varchar(50) DEFAULT NULL,
  `nextofkin` varchar(30) DEFAULT NULL,
  `nextofkin_phone` varchar(30) DEFAULT NULL,
  `nextofkin_address` varchar(50) DEFAULT NULL,
  `nextofkin_relationship` varchar(15) DEFAULT NULL,
  `activate_mobile` tinyint(4) NOT NULL DEFAULT 0,
  `sync_mobile` tinyint(4) NOT NULL DEFAULT 0,
  `status` varchar(100) NOT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `city` (`city`),
  KEY `country` (`country`),
  KEY `user_id` (`user_id`),
  KEY `user_account_type` (`user_account_type`),
  KEY `org_ig` (`org_id`),
  KEY `web_id` (`web_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=100166 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `user_groups`
--

DROP TABLE IF EXISTS `user_groups`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `user_groups` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `name` varchar(30) NOT NULL,
  `description` text DEFAULT NULL,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `permissions` text DEFAULT NULL,
  `dept` int(11) DEFAULT NULL,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=19 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `user_logins`
--

DROP TABLE IF EXISTS `user_logins`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `user_logins` (
  `login_id` int(10) NOT NULL AUTO_INCREMENT,
  `patient_id` int(11) DEFAULT NULL,
  `ssn_or_nin` varchar(100) DEFAULT NULL,
  `staff_id` int(11) DEFAULT NULL,
  `uhi` bigint(11) DEFAULT NULL,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `local_login_id` int(11) DEFAULT NULL,
  `employee_id` varchar(20) DEFAULT NULL,
  `username` varchar(25) DEFAULT NULL,
  `email` varchar(100) DEFAULT NULL,
  `alt_email` varchar(70) DEFAULT NULL,
  `phone` varchar(30) DEFAULT NULL,
  `alt_phone` varchar(30) DEFAULT NULL,
  `old_phone_numbers` varchar(50) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `user_type` tinyint(4) NOT NULL DEFAULT 1,
  `password` text NOT NULL,
  `first_name` varchar(50) NOT NULL,
  `mid_name` varchar(30) DEFAULT NULL,
  `last_name` varchar(50) NOT NULL,
  `dob` date DEFAULT NULL,
  `gender` varchar(1) NOT NULL DEFAULT 'M',
  `salary_structure_id` tinyint(4) DEFAULT 0,
  `appraisal_fixed` tinyint(4) NOT NULL DEFAULT 0,
  `anniversary_date` date DEFAULT NULL,
  `dept` tinyint(4) DEFAULT NULL,
  `job_title` varchar(255) DEFAULT NULL,
  `specialist_type` tinyint(4) DEFAULT NULL,
  `is_consultant` tinyint(4) NOT NULL DEFAULT 0,
  `staff_type` tinyint(4) DEFAULT 0,
  `logged_in_out` tinyint(4) NOT NULL DEFAULT 0,
  `last_login` timestamp NULL DEFAULT NULL,
  `user_permissions` text DEFAULT NULL,
  `controlcentre_permissions` text DEFAULT NULL,
  `status` varchar(100) NOT NULL,
  `payment_status` varchar(20) NOT NULL DEFAULT 'approved',
  `module_permissions` text DEFAULT NULL,
  `module_permissions_keep` text DEFAULT NULL,
  `consultation_permissions` text DEFAULT NULL,
  `hmo_exclusions` text DEFAULT NULL,
  `consultation_default_page` varchar(30) NOT NULL DEFAULT ' consultations-detailed-notes',
  `show_critical_data_onload` tinyint(4) NOT NULL DEFAULT 1,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `created_by2` int(11) DEFAULT NULL,
  `mailing_status` tinyint(4) NOT NULL DEFAULT 1,
  `last_mail_date` datetime DEFAULT NULL,
  `usertoken` varchar(50) DEFAULT NULL,
  `verifylink` varchar(255) DEFAULT NULL,
  `photo` varchar(255) DEFAULT NULL,
  `signature` varchar(255) DEFAULT NULL,
  `folder_location_code` varchar(20) DEFAULT NULL,
  `account_number` varchar(12) DEFAULT NULL,
  `bank_name` varchar(100) DEFAULT NULL,
  `gtb_bank_code` varchar(15) DEFAULT NULL,
  `fidelity_bank_code` varchar(15) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `hmo_package` varchar(10) DEFAULT NULL,
  `hmo_org_id` int(11) DEFAULT 0,
  `background_img` varchar(255) DEFAULT NULL,
  `default_language` varchar(7) DEFAULT 'en',
  `house_use_patient` tinyint(4) NOT NULL DEFAULT 0,
  `note` text DEFAULT NULL,
  `timeZone` varchar(100) NOT NULL DEFAULT 'Africa/Lagos',
  `login_code` varchar(255) DEFAULT NULL,
  `appointment_token` varchar(10) DEFAULT NULL,
  `attendance_tag_number` varchar(15) DEFAULT NULL,
  `mcs_registration` tinyint(4) DEFAULT NULL,
  `mcs_status` tinyint(4) DEFAULT NULL,
  `mcs_title` varchar(100) DEFAULT NULL,
  `mcs_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `referral_organization` varchar(100) DEFAULT NULL,
  `organization_account_id` int(11) DEFAULT NULL,
  `hmo_account_id` int(11) DEFAULT NULL,
  `sales_package_id` int(11) DEFAULT NULL,
  `package_start_date` date DEFAULT NULL,
  `package_members_ids` text DEFAULT NULL,
  `disallow_offsite_login` tinyint(4) NOT NULL DEFAULT 0,
  `insurance_details` text DEFAULT NULL,
  PRIMARY KEY (`login_id`),
  UNIQUE KEY `username` (`username`),
  UNIQUE KEY `uhi` (`uhi`),
  KEY `user_type` (`user_type`),
  KEY `dept` (`dept`),
  KEY `facility_id` (`facility_id`),
  KEY `email` (`email`) USING BTREE COMMENT 'Email has to be unique',
  KEY `first_name` (`first_name`) USING BTREE,
  KEY `last_name` (`last_name`)
) ENGINE=InnoDB AUTO_INCREMENT=125114 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `user_logins_imp`
--

DROP TABLE IF EXISTS `user_logins_imp`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `user_logins_imp` (
  `login_id` int(10) NOT NULL AUTO_INCREMENT,
  `patient_id` int(11) DEFAULT NULL,
  `ssn_or_nin` varchar(100) DEFAULT NULL,
  `staff_id` int(11) DEFAULT NULL,
  `uhi` bigint(11) DEFAULT NULL,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `local_login_id` int(11) DEFAULT NULL,
  `employee_id` varchar(20) DEFAULT NULL,
  `username` varchar(25) DEFAULT NULL,
  `email` varchar(100) DEFAULT NULL,
  `alt_email` varchar(70) DEFAULT NULL,
  `phone` varchar(30) DEFAULT NULL,
  `alt_phone` varchar(30) DEFAULT NULL,
  `old_phone_numbers` varchar(50) DEFAULT NULL,
  `description` text DEFAULT NULL,
  `user_type` tinyint(4) NOT NULL DEFAULT 1,
  `password` text NOT NULL,
  `first_name` varchar(50) NOT NULL,
  `mid_name` varchar(30) DEFAULT NULL,
  `last_name` varchar(50) NOT NULL,
  `dob` date DEFAULT NULL,
  `gender` varchar(1) NOT NULL DEFAULT 'M',
  `salary_structure_id` tinyint(4) DEFAULT 0,
  `appraisal_fixed` tinyint(4) NOT NULL DEFAULT 0,
  `anniversary_date` date DEFAULT NULL,
  `dept` tinyint(4) DEFAULT NULL,
  `job_title` varchar(255) DEFAULT NULL,
  `specialist_type` tinyint(4) DEFAULT NULL,
  `is_consultant` tinyint(4) NOT NULL DEFAULT 0,
  `staff_type` tinyint(4) DEFAULT 0,
  `logged_in_out` tinyint(4) NOT NULL DEFAULT 0,
  `last_login` timestamp NULL DEFAULT NULL,
  `user_permissions` text DEFAULT NULL,
  `controlcentre_permissions` text DEFAULT NULL,
  `status` varchar(100) NOT NULL,
  `payment_status` varchar(20) NOT NULL DEFAULT 'approved',
  `module_permissions` text DEFAULT NULL,
  `module_permissions_keep` text DEFAULT NULL,
  `consultation_permissions` text DEFAULT NULL,
  `hmo_exclusions` text DEFAULT NULL,
  `consultation_default_page` varchar(30) NOT NULL DEFAULT ' consultations-detailed-notes',
  `show_critical_data_onload` tinyint(4) NOT NULL DEFAULT 1,
  `created_at` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `created_by2` int(11) DEFAULT NULL,
  `mailing_status` tinyint(4) NOT NULL DEFAULT 1,
  `last_mail_date` datetime DEFAULT NULL,
  `usertoken` varchar(50) DEFAULT NULL,
  `verifylink` varchar(255) DEFAULT NULL,
  `photo` varchar(255) DEFAULT NULL,
  `signature` varchar(255) DEFAULT NULL,
  `folder_location_code` varchar(20) DEFAULT NULL,
  `account_number` varchar(12) DEFAULT NULL,
  `bank_name` varchar(100) DEFAULT NULL,
  `gtb_bank_code` varchar(15) DEFAULT NULL,
  `fidelity_bank_code` varchar(15) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `hmo_package` varchar(10) DEFAULT NULL,
  `hmo_org_id` int(11) DEFAULT 0,
  `background_img` varchar(255) DEFAULT NULL,
  `default_language` varchar(7) DEFAULT 'en',
  `house_use_patient` tinyint(4) NOT NULL DEFAULT 0,
  `note` text DEFAULT NULL,
  `timeZone` varchar(100) NOT NULL DEFAULT 'Africa/Lagos',
  `login_code` varchar(255) DEFAULT NULL,
  `appointment_token` varchar(10) DEFAULT NULL,
  `attendance_tag_number` varchar(15) DEFAULT NULL,
  `mcs_registration` tinyint(4) DEFAULT NULL,
  `mcs_status` tinyint(4) DEFAULT NULL,
  `mcs_title` varchar(100) DEFAULT NULL,
  `mcs_fee` decimal(15,2) NOT NULL DEFAULT 0.00,
  `referral_organization` varchar(100) DEFAULT NULL,
  `organization_account_id` int(11) DEFAULT NULL,
  `hmo_account_id` int(11) DEFAULT NULL,
  `sales_package_id` int(11) DEFAULT NULL,
  `package_start_date` date DEFAULT NULL,
  `package_members_ids` text DEFAULT NULL,
  `disallow_offsite_login` tinyint(4) NOT NULL DEFAULT 0,
  `insurance_details` text DEFAULT NULL,
  PRIMARY KEY (`login_id`),
  UNIQUE KEY `username` (`username`),
  UNIQUE KEY `uhi` (`uhi`),
  KEY `user_type` (`user_type`),
  KEY `dept` (`dept`),
  KEY `facility_id` (`facility_id`),
  KEY `email` (`email`) USING BTREE COMMENT 'Email has to be unique',
  KEY `first_name` (`first_name`) USING BTREE,
  KEY `last_name` (`last_name`)
) ENGINE=InnoDB AUTO_INCREMENT=78689 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `vitalsigns`
--

DROP TABLE IF EXISTS `vitalsigns`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `vitalsigns` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `reading_date` datetime NOT NULL,
  `temperature` varchar(10) DEFAULT NULL,
  `height` varchar(7) DEFAULT NULL,
  `weight` varchar(7) DEFAULT NULL,
  `bp` varchar(10) DEFAULT NULL,
  `pulse` varchar(10) DEFAULT NULL,
  `respiration` varchar(10) DEFAULT NULL,
  `oxygen` varchar(7) DEFAULT NULL,
  `blood_sugar` varchar(10) DEFAULT NULL,
  `note` text DEFAULT NULL,
  `sfh` decimal(10,2) DEFAULT NULL,
  `fhr` int(11) DEFAULT NULL,
  `ega` int(11) DEFAULT NULL,
  `lmp` date DEFAULT NULL,
  PRIMARY KEY (`id`),
  KEY `patient_id` (`patient_id`,`temperature`,`reading_date`,`bp`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=327222 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `waiting_list`
--

DROP TABLE IF EXISTS `waiting_list`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `waiting_list` (
  `waiting_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `name` varchar(70) NOT NULL,
  `phone` varchar(15) DEFAULT NULL,
  `email` varchar(100) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `specialist_type` varchar(30) NOT NULL DEFAULT 'GP',
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `last_updated` datetime DEFAULT NULL,
  `created_by` int(11) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'pending',
  `nurse_seen` tinyint(4) NOT NULL DEFAULT 0,
  `priority` varchar(10) NOT NULL DEFAULT 'regular',
  `sent_by` int(11) DEFAULT NULL,
  `sent_to` int(11) DEFAULT NULL,
  `seen_by_doctor` int(11) DEFAULT NULL,
  `seen_by_nurse` tinyint(4) NOT NULL DEFAULT 0,
  `seen_by` int(11) DEFAULT NULL,
  `closed_by` int(11) NOT NULL,
  `time_closed` datetime NOT NULL,
  `cancelled_by` int(11) DEFAULT NULL,
  `current_dept` tinyint(4) DEFAULT NULL,
  `message` text DEFAULT NULL,
  `paid_to_queue` int(11) NOT NULL DEFAULT 0,
  `amount_to_queue` decimal(8,2) NOT NULL DEFAULT 0.00,
  `authorized_by` int(11) DEFAULT NULL,
  `action_status` int(11) DEFAULT NULL,
  `tag_number` varchar(10) DEFAULT NULL,
  `qms_name` varchar(30) DEFAULT NULL,
  `is_a_visitor` tinyint(4) NOT NULL DEFAULT 0,
  `photo` text DEFAULT NULL,
  `patient_type` varchar(15) DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`waiting_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=228288 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `waiting_list_7th_april_2025`
--

DROP TABLE IF EXISTS `waiting_list_7th_april_2025`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `waiting_list_7th_april_2025` (
  `waiting_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `name` varchar(70) NOT NULL,
  `phone` varchar(15) DEFAULT NULL,
  `email` varchar(100) DEFAULT NULL,
  `address` varchar(255) DEFAULT NULL,
  `billing_group` int(11) DEFAULT NULL,
  `specialist_type` varchar(30) NOT NULL DEFAULT 'GP',
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `last_updated` datetime DEFAULT NULL,
  `created_by` int(11) DEFAULT NULL,
  `status` varchar(10) NOT NULL DEFAULT 'pending',
  `nurse_seen` tinyint(4) NOT NULL DEFAULT 0,
  `priority` varchar(10) NOT NULL DEFAULT 'regular',
  `sent_by` int(11) DEFAULT NULL,
  `sent_to` int(11) DEFAULT NULL,
  `seen_by_doctor` int(11) DEFAULT NULL,
  `seen_by_nurse` tinyint(4) NOT NULL DEFAULT 0,
  `seen_by` int(11) DEFAULT NULL,
  `closed_by` int(11) NOT NULL,
  `time_closed` datetime NOT NULL,
  `cancelled_by` int(11) DEFAULT NULL,
  `current_dept` tinyint(4) DEFAULT NULL,
  `message` text DEFAULT NULL,
  `paid_to_queue` int(11) NOT NULL DEFAULT 0,
  `amount_to_queue` decimal(8,2) NOT NULL DEFAULT 0.00,
  `authorized_by` int(11) DEFAULT NULL,
  `action_status` int(11) DEFAULT NULL,
  `tag_number` varchar(10) DEFAULT NULL,
  `qms_name` varchar(30) DEFAULT NULL,
  `is_a_visitor` tinyint(4) NOT NULL DEFAULT 0,
  `photo` text DEFAULT NULL,
  `patient_type` varchar(15) DEFAULT NULL,
  `note` text DEFAULT NULL,
  PRIMARY KEY (`waiting_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=225127 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `waiting_list_movements`
--

DROP TABLE IF EXISTS `waiting_list_movements`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `waiting_list_movements` (
  `waiting_movement_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `patient_id` int(11) NOT NULL,
  `waiting_id` int(11) DEFAULT NULL,
  `name` varchar(70) NOT NULL,
  `billing_group` tinyint(4) DEFAULT NULL,
  `date_created` timestamp NOT NULL DEFAULT current_timestamp(),
  `created_by` int(11) DEFAULT NULL,
  `sent_by` int(11) DEFAULT NULL,
  `sent_to` int(11) DEFAULT NULL,
  `from_dept` tinyint(4) DEFAULT NULL,
  `to_dept` tinyint(4) DEFAULT NULL,
  `last_dept_timespent` int(11) DEFAULT NULL,
  `is_a_visitor` tinyint(4) NOT NULL DEFAULT 0,
  `status` varchar(10) NOT NULL DEFAULT 'pending',
  `message` text DEFAULT NULL,
  PRIMARY KEY (`waiting_movement_id`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=478693 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `wardrounds`
--

DROP TABLE IF EXISTS `wardrounds`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `wardrounds` (
  `rounds_id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL DEFAULT 0,
  `rounds_type` varchar(30) DEFAULT NULL,
  `patient_id` int(11) NOT NULL,
  `user_id` int(11) NOT NULL,
  `images` text DEFAULT NULL,
  `doctor` int(30) DEFAULT 0,
  `trans_date` datetime NOT NULL,
  PRIMARY KEY (`rounds_id`),
  KEY `patient_id` (`patient_id`,`doctor`,`trans_date`),
  KEY `appointment_type` (`rounds_type`),
  KEY `facility_id` (`facility_id`)
) ENGINE=InnoDB AUTO_INCREMENT=5630 DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `whatsapp_business`
--

DROP TABLE IF EXISTS `whatsapp_business`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `whatsapp_business` (
  `id` int(11) NOT NULL AUTO_INCREMENT,
  `facility_id` int(11) NOT NULL,
  `patient_id` int(11) NOT NULL,
  `wa_id` varchar(25) DEFAULT NULL,
  `contact_name` varchar(100) DEFAULT NULL,
  `message_id` varchar(25) DEFAULT NULL,
  `from_number` varchar(15) DEFAULT NULL,
  `timestamp` timestamp NULL DEFAULT NULL,
  `message_type` varchar(7) DEFAULT NULL,
  `phone_number_id` varchar(15) DEFAULT NULL,
  `display_phone_number` varchar(15) DEFAULT NULL,
  `message` text NOT NULL,
  `created_by` int(11) DEFAULT NULL,
  `created_at` datetime NOT NULL DEFAULT current_timestamp(),
  `modified_at` datetime DEFAULT NULL,
  `status` tinyint(4) NOT NULL DEFAULT 1,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB AUTO_INCREMENT=2 DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_general_ci;
/*!40101 SET character_set_client = @saved_cs_client */;

--
-- Table structure for table `years`
--

DROP TABLE IF EXISTS `years`;
/*!40101 SET @saved_cs_client     = @@character_set_client */;
/*!40101 SET character_set_client = utf8 */;
CREATE TABLE `years` (
  `year` int(11) NOT NULL,
  UNIQUE KEY `year` (`year`)
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;
/*!40101 SET character_set_client = @saved_cs_client */;
/*!40103 SET TIME_ZONE=@OLD_TIME_ZONE */;

/*!40101 SET SQL_MODE=@OLD_SQL_MODE */;
/*!40014 SET FOREIGN_KEY_CHECKS=@OLD_FOREIGN_KEY_CHECKS */;
/*!40014 SET UNIQUE_CHECKS=@OLD_UNIQUE_CHECKS */;
/*!40101 SET CHARACTER_SET_CLIENT=@OLD_CHARACTER_SET_CLIENT */;
/*!40101 SET CHARACTER_SET_RESULTS=@OLD_CHARACTER_SET_RESULTS */;
/*!40101 SET COLLATION_CONNECTION=@OLD_COLLATION_CONNECTION */;
/*!40111 SET SQL_NOTES=@OLD_SQL_NOTES */;

-- Dump completed on 2026-12-09  9:09:47
