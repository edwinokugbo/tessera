-- phpMyAdmin SQL Dump
-- version 5.2.0
-- https://www.phpmyadmin.net/
--
-- Host: 127.0.0.1
-- Generation Time: Dec 10, 2026 at 02:05 AM
-- Server version: 10.4.27-MariaDB
-- PHP Version: 7.4.33

SET SQL_MODE = "NO_AUTO_VALUE_ON_ZERO";
START TRANSACTION;
SET time_zone = "+00:00";


/*!40101 SET @OLD_CHARACTER_SET_CLIENT=@@CHARACTER_SET_CLIENT */;
/*!40101 SET @OLD_CHARACTER_SET_RESULTS=@@CHARACTER_SET_RESULTS */;
/*!40101 SET @OLD_COLLATION_CONNECTION=@@COLLATION_CONNECTION */;
/*!40101 SET NAMES utf8mb4 */;

--
-- Database: `medikaln_saasdb`
--

-- --------------------------------------------------------

--
-- Table structure for table `admissions`
--

CREATE TABLE `admissions` (
  `admission_id` int(11) NOT NULL,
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
  `patient_type` varchar(15) DEFAULT NULL
) ENGINE=InnoDB DEFAULT CHARSET=latin1 COLLATE=latin1_swedish_ci;

--
-- Dumping data for table `admissions`
--

INSERT INTO `admissions` (`admission_id`, `facility_id`, `ward`, `bed`, `room_type`, `startdate`, `enddate`, `patient_id`, `status`, `note`, `price`, `action_status`, `date_created`, `patient_type`) VALUES
(1, 2, 'Male', '011A', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(2, 2, 'Female', '01', 'ward', '2023-07-20 00:00:00', '2023-07-20 00:00:00', 309, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(3, 2, 'Male', '02', 'ward', '2026-02-27 06:34:00', '0000-00-00 00:00:00', 32420, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(4, 2, 'Female', '02', 'ward', '2026-02-27 06:26:00', '0000-00-00 00:00:00', 78688, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(5, 2, 'Children', '005', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', 'sdsdsds', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(15, 2, 'Children', 'Executive', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(16, 2, 'Male', '03', NULL, '2026-02-27 06:39:00', '0000-00-00 00:00:00', 55188, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(17, 2, 'Male', '04', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(18, 2, 'Male', 'Private 01', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(19, 2, 'Male', 'Private 02', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(20, 2, 'Top Floor', 'Executive Bed', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(21, 2, 'Top Floor', 'Bed 02', NULL, '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(22, 2, 'Executive', 'Room 1', 'ward', '2025-10-20 09:18:00', NULL, 66104, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(24, 7, 'WARD 1', 'BED 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(26, 7, 'WARD 2', 'BED 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(28, 7, 'WARD 3', 'BED1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(30, 7, 'WARD 4', 'BED1', 'ward', '2025-04-19 01:31:00', '0000-00-00 00:00:00', 64750, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(34, 7, 'WARD 6', 'BED 1', 'ward', '2025-04-19 11:33:00', '0000-00-00 00:00:00', 60193, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(39, 7, 'AMENITY WARD 2', 'BED 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(41, 8, 'Childrens', '01', NULL, '2020-04-13 00:00:00', '2020-04-13 00:00:00', 6342, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', NULL),
(44, 7, 'WARD 5', 'BED 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(46, 7, 'WARD 7', 'BED 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(47, 7, 'WARD 7', 'BED 2', 'ward', '2025-04-20 09:52:00', '0000-00-00 00:00:00', 6977, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'family-master'),
(48, 7, 'AMENITY WARD 1', 'BED 1', 'ward', '2025-04-16 08:21:00', '0000-00-00 00:00:00', 64184, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(50, 132, 'MALE WARD', '002', 'ward', NULL, NULL, 63780, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(51, 132, 'MALE WARD', '003', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(52, 132, 'MALE WARD', '004', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(53, 132, 'MALE WARD', '005', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 78264, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(54, 132, 'MALE WARD', '006', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 72034, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(55, 132, 'MALE WARD', '007', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(56, 132, 'MALE WARD', '008', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(57, 132, 'MALE WARD', '009', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(58, 132, 'MALE WARD', '010', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(59, 132, 'FEMALE WARD', '001', 'ward', '2025-04-20 00:00:00', '2025-04-20 00:00:00', 78642, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(62, 132, 'FEMALE WARD', '002', 'ward', '2025-04-17 10:23:43', '2025-04-17 10:23:43', 57691, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(64, 132, 'FEMALE WARD', '003', 'ward', '2025-04-20 05:17:00', '0000-00-00 00:00:00', 23363, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(65, 132, 'FEMALE WARD', '004', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(66, 132, 'FEMALE WARD', '005', 'ward', '2025-04-13 02:54:00', '0000-00-00 00:00:00', 40775, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(68, 132, 'FEMALE WARD', '006', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(70, 132, 'FEMALE WARD', '007', 'ward', '2025-04-20 12:37:00', '0000-00-00 00:00:00', 78665, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(72, 132, 'FEMALE WARD', '008', 'ward', '2025-04-20 02:17:00', '0000-00-00 00:00:00', 78658, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(74, 132, 'FEMALE WARD', '009', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 22932, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(76, 132, 'FEMALE WARD', '010', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(77, 132, 'FEMALE WARD', '011', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(78, 132, 'PAEDIATRICS WARD', '001', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '4500.00', NULL, '2024-01-31 09:13:30', 'personal'),
(81, 132, 'PAEDIATRICS WARD', '002', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '4500.00', NULL, '2024-01-31 09:13:30', 'personal'),
(82, 132, 'PAEDIATRICS WARD', '003', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '4500.00', NULL, '2024-01-31 09:13:30', 'personal'),
(83, 132, 'PAEDIATRICS WARD', '004', 'ward', '2025-04-16 05:22:32', '2025-04-16 05:22:32', 78477, 'taken', '', '4500.00', NULL, '2024-01-31 09:13:30', 'personal'),
(86, 132, 'PAEDIATRICS WARD', '005', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '4500.00', NULL, '2024-01-31 09:13:30', 'personal'),
(87, 132, 'PAEDIATRICS WARD', '006', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '4500.00', NULL, '2024-01-31 09:13:30', 'personal'),
(90, 132, 'SPECIAL CARE BABY UNIT', '001', 'ward', '2025-04-20 08:59:00', '0000-00-00 00:00:00', 78654, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(91, 132, 'SPECIAL CARE BABY UNIT', '002', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(92, 132, 'SPECIAL CARE BABY UNIT', '003', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(93, 132, 'SPECIAL CARE BABY UNIT', '004', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(94, 132, 'EMERGENCY ROOM', '001', 'emergency', '2025-04-18 05:12:00', '0000-00-00 00:00:00', 78610, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(95, 132, 'EMERGENCY ROOM', '002', 'emergency', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 78360, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(96, 132, 'EMERGENCY ROOM', '003', 'emergency', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 77642, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(97, 132, 'EMERGENCY ROOM', '004', 'emergency', '2025-04-19 08:15:00', '0000-00-00 00:00:00', 69944, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(98, 132, 'EMERGENCY ROOM', '005', 'emergency', '2025-04-19 08:15:00', '0000-00-00 00:00:00', 78646, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(99, 132, 'EMERGENCY ROOM', '006', 'emergency', '2025-04-20 07:58:13', '2025-04-20 07:58:13', 78672, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(103, 132, 'POSTNATAL WARD', '001', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(104, 132, 'POSTNATAL WARD', '002', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(105, 132, 'LYING IN WARD', '001', 'ward', '2025-04-20 02:51:34', '2025-04-20 02:51:34', 48499, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(106, 132, 'LYING IN WARD', '002', 'ward', '2025-04-16 01:37:00', '0000-00-00 00:00:00', 18836, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(107, 132, 'LYING IN WARD', '003', 'ward', '2025-04-19 09:10:30', '2025-04-19 09:10:30', 78162, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(108, 132, 'LYING IN WARD', '004', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(109, 132, 'LYING IN WARD', '005', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(110, 132, 'LYING IN WARD', '006', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(111, 132, 'GYNAEPOST OP WARD', '001', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(112, 132, 'GYNAEPOST OP WARD', '002', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(113, 132, 'GYNAEPOST OP WARD', '003', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(114, 132, 'AMENITY WARD 1', 'AMENITY WARD 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(115, 132, 'AMENITY WARD 2', 'AMENITY WARD 2', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 15401, 'taken', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(116, 132, 'AMENITY WARD 3', 'AMENITY WARD 3', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(117, 132, 'VIP WARD 1', 'VIP WARD 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'family-master'),
(118, 132, 'ISOLATION WARD', '001', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-01-31 09:13:30', 'personal'),
(120, 132, 'ISOLATION WARD', '002', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', NULL),
(121, 132, 'MALE WARD', '001', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(128, 132, 'OBSERVATION /RECOVERY ROOM', '001', 'recovery', '2025-10-13 11:14:00', '2025-10-13 11:14:00', 15401, 'vacant', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(129, 132, 'OBSERVATION/RECOVERY  ROOM', '002', 'recovery', '2025-04-20 06:17:37', '2025-04-20 06:17:37', 78650, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(130, 132, 'OBSERVATION/RECOVERY  ROOM', '003', 'recovery', '2025-04-20 10:37:35', '2025-04-20 10:37:35', 78680, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(131, 132, 'OBSERVATION/RECOVERY  ROOM', '004', 'recovery', '2025-04-12 07:23:58', '2025-04-12 07:23:58', 78195, 'taken', '', '5000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(143, 7, 'WARD 6', 'BED 2', 'ward', '2025-04-20 08:22:00', '0000-00-00 00:00:00', 46798, 'taken', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(144, 7, 'WARD 6', 'BED 3', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(145, 7, 'WARD 6', 'BED 4', '', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(146, 7, 'WARD 6', 'BED 5', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(147, 7, 'WARD 6', 'BED 6', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(148, 7, 'WARD 6', 'BED 7', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(149, 7, 'WARD 6', 'BED 8', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'antenatal'),
(150, 7, 'ICU WARD', 'BED 1', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '100000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(151, 7, 'ICU WARD', 'BED 2', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '100000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(152, 7, 'DIALYSIS', 'BED 1', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', NULL, 'vacant', NULL, '60000.00', NULL, '2024-01-31 09:13:30', NULL),
(153, 7, 'DIALYSIS', 'BED 2', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', NULL, 'vacant', NULL, '60000.00', NULL, '2024-01-31 09:13:30', NULL),
(154, 7, 'NIC UNIT', 'BED 1', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'family-member'),
(155, 7, 'NIC UNIT', 'BED 2', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(156, 7, 'NIC UNIT', 'BED 3', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(157, 7, 'NIC UNIT', 'BED 4', 'recovery', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-01-31 09:13:30', 'personal'),
(167, 137, 'General Ward', 'Bed 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-01-31 09:13:30', NULL),
(168, 137, 'General Ward', 'Bed 2', 'ward', '2023-07-11 00:00:00', '2023-07-11 00:00:00', 0, 'taken', '', '30000.00', NULL, '2024-01-31 09:13:30', NULL),
(169, 137, 'General Ward', 'Bed 3', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', 'versailles', '30000.00', NULL, '2024-01-31 09:13:30', NULL),
(170, 137, 'VIP', 'Bed 1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', NULL, 'vacant', NULL, '100000.00', NULL, '2024-01-31 09:13:30', NULL),
(171, 137, 'Emergency Room', 'Bed 1', 'emergency', NULL, NULL, NULL, 'vacant', NULL, '0.00', NULL, '2024-01-31 09:13:30', NULL),
(172, 137, 'Surgery Room', 'Bed 1', 'theatre', NULL, NULL, NULL, 'vacant', NULL, '0.00', NULL, '2024-01-31 09:13:30', NULL),
(173, 137, 'Recovery Room', 'Bed 1', 'recovery', NULL, NULL, NULL, 'vacant', NULL, '0.00', NULL, '2024-01-31 09:13:30', NULL),
(174, 137, 'VVIP', 'Bed 1', 'ward', NULL, NULL, NULL, 'vacant', NULL, '150000.00', NULL, '2024-01-31 09:13:30', NULL),
(175, 137, 'Private', 'Bed 1', 'ward', NULL, NULL, NULL, 'vacant', NULL, '75000.00', NULL, '2024-01-31 09:13:30', NULL),
(176, 133, 'Ward 1', '1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', 'Summary of the above name patient seen and admitted in CAMP CLINIC \r\n\r\nPatient came to the clinic on 6/3/2025 met Morning Duty Nurse Nurse Ajayi) and C/O of known Malaria from OBU Clinic and was placed on IM Emal injection. Due to no network patient Hx was not documented on EMR from OBU for continuity of care. At camp Clinic he met with Nurse Ajayi who administered his second dose of Emal but patient C/O restlessness and insomnia. O/E Examination by same Nurse on duty, patient was Afebrile and not pale, with V/S        T: 37.2        PR: 101b/m         BP:120/80mmHg      RR: 20c/m     Spo2: 97%. Base on the above result and complain the nurse Did RBS 6.7mmol/l, IVF N/S 500mls alt D/S 500mls 1L stat and then IL 8hlry. IV PCM 1g stat. \r\n\r\nOn taking over the shift in the morning by Nur George patent V/S where stable with  T: 37.2        PR: 84b/m         BP:120/80mmHg      RR: 20c/m     Spo2: 98% and was discharged home.  Same day @ 6:03pm patient came back with same Complain, met with nurse on duty (Nur George) with V/S  T: 38.4       PR: 107b/m         BP:120/80mmHg      RR: 20c/m     Spo2: 97%. Base on above V/S and Complain he was admitted for observation on IVF N/S 1L NlS alt 5% D/S  8hly for 24hrs +3cc Bco, IM Diclofenac 75mg stat, IV  PCM 1g stat, Informed Dr Toba and PNO Manzanni. \r\n\r\nAt 6:05pm the above named patient was taken over by me (Nurse Felicia) on IVF R/L of about 100mls in progress. Verbalized he is better than before.  T: 37.5       PR: 93b/m         BP:120/80mmHg      RR: 20c/m     Spo2: 96%. He was reviewed by PNO manzanni who encouraged close Temp. Monitoring and to do control next day if possible to switch Emal with Artesunate after control and test result is not satisfactory. V/S esp. Temp was closely monitored. \r\n\r\nAt 12:00am Pt. Temp. was checked and Temp. 37.8. At 2:00am ward round, patient was febrile with Temp. 38.9 chrx with chills and rigor, AC was turned off and patient was covered with blanket with intermittent tepid sponge. Tab PCM Ig stat with little effect. Temp rechecked 38.3 after 1hr. At 3:30am patient verbalized he is generally weak due to the cold, he was encouraged to sip little amount of H20 and he eat 1pices of banana which he vomited. Temp check and result was 38.3 IV PCM Ig stat and was encouraged to sleep. \r\n\r\nAt 4:00am patient was observed sweating, he was exposed off duvet. V/S check  T: 37.5        PR: 107b/m         BP:100/70mmHg      RR: 20c/m     Spo2: 97% and generally stable. FBS 4.5mmol/L. At 6:00am patient was checked. He made a fair shift but he was unable to maintained straight sleep due to intermittent cold, febrile, and rigor. He was reassured this morning to eat something for breakfast. V/S this morning  T: 36.1        PR: 83b/m         BP:100/80mmHg      RR: 18c/m     Spo2: 98%.  PNO Manzanni called this morning  to check on the patient  @ 7.34am and encouraged to Refer him to OBU for further investigations and proper management.  Patient was informed and he consent. Proper hand over done.', '0.00', NULL, '2024-02-20 10:14:06', 'personal'),
(177, 133, 'Ward 1', '2', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-02-20 10:14:20', 'personal'),
(178, 133, 'Ward 1', '3', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-02-20 10:14:44', 'personal'),
(179, 133, 'Ward 3', '1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-02-20 10:18:45', 'personal'),
(180, 133, 'Ward 3', '2', 'ward', NULL, NULL, NULL, 'vacant', NULL, '0.00', NULL, '2024-02-20 10:18:55', NULL),
(181, 133, 'Ward 3', '3', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-02-20 10:19:03', 'personal'),
(183, 133, 'Ward 2', '2', 'ward', '2025-03-23 10:05:50', '2025-03-23 10:05:50', 77429, 'taken', '- Patient was rushed into the clinic by his colleague with the history of RTA.\r\n- Patient said he fell with the company bike he was riding at the Obu gate.\r\n- He said he is feeling severe pain at the head of the right femur.\r\n- He said he had fracture at the same region some years ago.\r\nO/e Nil open injury seen at affected site, afebrile, not pale, not dehydrated , acyanosed,\r\n\r\n- PLAN\r\n- Set iv canular\r\n- Give IVF R/L 500mls Stat.\r\n- Continue with IVF 500mls D/W 6 hrly.\r\n- Immobilise affected leg.\r\n- Apply ice pack to affected site.\r\n- IV Bco into alternate infusion.\r\n- Give Sublingual Nife 20mg stat.( 9:15 am)\r\n- Give Tab HCT 25mg after 1 hr after Sublingual Nife.\r\n- Give IM Diclofenac 75mg Stat.( 9:10 am)\r\n- Give Tab Cocodamol 16 mg/1g if patient complaint of pain.\r\n- inform Dr Sam or Dr Toba\r\n- Do FBS - 5.8 mmol/L\r\n- Dr Sam informed\r\n\r\n', '0.00', NULL, '2024-02-20 15:47:15', 'personal'),
(184, 133, 'Ward 2', '3', 'ward', '2025-04-19 07:59:37', '2025-04-19 07:59:37', 74852, 'taken', 'Plan;\r\nIV 5% D/s 1ltr st.\r\nIV Pcm 1g st.\r\nEnsure close monitoring\r\nInform Dr. Toba and PNO', '0.00', NULL, '2024-02-20 15:47:23', 'personal'),
(185, 133, 'Ward 2', '4', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', 'IV cipro 500mg\r\nTab pcm ig tds \r\nthe above drugs administered at 4:40pm', '0.00', NULL, '2024-02-20 15:47:31', 'personal'),
(188, 132, 'VIP WARD 2', 'VIP WARD 2', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-04-21 16:06:43', 'antenatal'),
(208, 7, 'WARD 7', 'BED 3', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-05-04 19:31:17', 'personal'),
(209, 7, 'WARD 7', 'BED 4', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-05-04 19:36:33', 'personal'),
(211, 7, 'WARD 7', 'BED 5', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-05-04 19:37:23', 'personal'),
(212, 7, 'WARD 7', 'BED 6', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-05-04 19:37:29', 'personal'),
(213, 7, 'WARD 7', 'BED 7', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-05-05 11:10:13', 'personal'),
(223, 133, 'Ward 2', '1', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-06-19 11:53:36', 'personal'),
(225, 141, 'Male Medical Ward', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:36:00', 'personal'),
(226, 141, 'Male Medical Ward', 'BD - 02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:37:24', 'personal'),
(227, 141, 'Male Medical Ward', 'BD - 03', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:37:44', 'personal'),
(228, 141, 'Male Surgical Ward', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:40:57', 'personal'),
(229, 141, 'Male Surgical Ward', 'BD - 02', 'ward', NULL, NULL, NULL, 'vacant', NULL, '15000.00', NULL, '2024-07-10 11:41:13', NULL),
(230, 141, 'Intensive Care Unit (ICU)', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '0.00', NULL, '2024-07-10 11:42:12', 'personal'),
(231, 141, 'Intensive Care Unit (ICU)', 'BD - 02', 'ward', NULL, NULL, NULL, 'vacant', NULL, '0.00', NULL, '2024-07-10 11:42:26', NULL),
(232, 141, 'Intensive Care Unit (ICU)', 'BD - 03', 'ward', NULL, NULL, NULL, 'vacant', NULL, '0.00', NULL, '2024-07-10 11:42:37', NULL),
(233, 141, 'O & G', 'BD - 01', 'ward', '2025-04-16 04:09:00', '0000-00-00 00:00:00', 78483, 'taken', '', '15000.00', NULL, '2024-07-10 11:42:58', 'personal'),
(234, 141, 'O & G', 'BD - 02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:43:14', 'antenatal'),
(235, 141, 'O & G', 'BD - 03', 'ward', '2025-04-20 10:12:00', '0000-00-00 00:00:00', 75654, 'taken', '', '15000.00', NULL, '2024-07-10 11:43:37', 'antenatal'),
(236, 141, 'Female Surgical Ward', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:44:06', 'antenatal'),
(237, 141, 'Female Surgical Ward', 'BD - 02', 'ward', '2025-04-13 06:51:00', '0000-00-00 00:00:00', 78337, 'taken', '', '15000.00', NULL, '2024-07-10 11:44:21', 'personal'),
(238, 141, 'Female Surgical Ward', 'BD - 03', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '15000.00', NULL, '2024-07-10 11:44:34', 'personal'),
(239, 141, 'Private Ward - 01', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-07-10 11:45:56', 'antenatal'),
(240, 141, 'Private Ward - 02', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-07-10 11:46:37', 'antenatal'),
(241, 141, 'Paediatric Ward - 01', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '7500.00', NULL, '2024-07-10 11:47:29', 'antenatal'),
(242, 141, 'Paediatric Ward - 02', 'BD - 01', 'ward', '2025-04-16 03:15:00', '0000-00-00 00:00:00', 77695, 'taken', '', '7500.00', NULL, '2024-07-10 11:47:55', 'family-member'),
(243, 141, 'Paediatric Ward - 02', 'BD - 02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '7500.00', NULL, '2024-07-10 11:48:07', 'personal'),
(244, 141, 'Paediatric Ward - 02', 'BD - 03', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '7500.00', NULL, '2024-07-10 11:48:24', 'personal'),
(245, 141, 'Paediatric Ward - 03', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '7500.00', NULL, '2024-07-10 11:48:48', 'personal'),
(246, 141, 'NICU in-born', 'Incubator - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-07-10 11:49:46', 'personal'),
(247, 141, 'NICU out-born', 'Incubator - 02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '10000.00', NULL, '2024-07-10 11:50:15', 'personal'),
(248, 141, 'VIP - 01', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-07-10 11:51:05', 'personal'),
(249, 141, 'VIP - 02', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-07-10 11:51:20', 'antenatal'),
(250, 141, 'VIP - 03', 'BD - 01', 'ward', NULL, NULL, NULL, 'vacant', NULL, '30000.00', NULL, '2024-07-10 11:51:37', NULL),
(251, 141, 'VVIP', 'BD - 01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '40000.00', NULL, '2024-07-10 11:51:55', 'personal'),
(252, 140, 'Male Ward', 'BD-01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', 'Allergic to Pentazocine', '30000.00', NULL, '2024-10-11 16:26:11', 'personal'),
(253, 140, 'Male Ward', 'BD-02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-10-11 16:29:28', 'personal'),
(254, 140, 'Female Ward', 'BD-01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-10-11 16:29:52', 'personal'),
(255, 140, 'Female Ward', 'BD-02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-10-11 16:30:11', 'personal'),
(256, 140, 'Private Ward', 'BD-01', 'ward', NULL, NULL, NULL, 'vacant', NULL, '100000.00', NULL, '2024-10-11 16:30:36', NULL),
(257, 140, 'Paediatric Ward', 'BD-01', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-10-11 16:31:11', 'family-member'),
(258, 140, 'Paediatric Ward', 'BD-02', 'ward', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '30000.00', NULL, '2024-10-11 16:31:26', 'personal'),
(259, 140, 'Medical A&E', 'BD-01', 'emergency', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-10-11 16:32:36', 'personal'),
(260, 140, 'Medical A&E', 'BD-02', 'emergency', '0000-00-00 00:00:00', '0000-00-00 00:00:00', 0, 'vacant', '', '20000.00', NULL, '2024-10-11 16:32:36', 'personal'),
(261, 132, 'OBSERVATION/RECOVERY  ROOM', '007', 'recovery', NULL, NULL, NULL, 'vacant', NULL, '5000.00', NULL, '2025-10-13 12:08:45', NULL);

--
-- Indexes for dumped tables
--

--
-- Indexes for table `admissions`
--
ALTER TABLE `admissions`
  ADD PRIMARY KEY (`admission_id`),
  ADD KEY `ward` (`ward`,`patient_id`),
  ADD KEY `facility_id` (`facility_id`);

--
-- AUTO_INCREMENT for dumped tables
--

--
-- AUTO_INCREMENT for table `admissions`
--
ALTER TABLE `admissions`
  MODIFY `admission_id` int(11) NOT NULL AUTO_INCREMENT, AUTO_INCREMENT=262;
COMMIT;

/*!40101 SET CHARACTER_SET_CLIENT=@OLD_CHARACTER_SET_CLIENT */;
/*!40101 SET CHARACTER_SET_RESULTS=@OLD_CHARACTER_SET_RESULTS */;
/*!40101 SET COLLATION_CONNECTION=@OLD_COLLATION_CONNECTION */;
