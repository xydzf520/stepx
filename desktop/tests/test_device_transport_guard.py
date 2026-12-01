"""Check device selection on the ordinary Play package path without contacting a phone."""
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "scripts"))
from play_store import Phone, Problem


class TransportGuardTests(unittest.TestCase):
    def test_selected_phone_is_pinned_for_usb_wifi_and_mdns(self):
        for endpoint in ("PHONE123", "192.0.2.10:42123", "adb-PHONE123-test._adb-tls-connect._tcp"):
            with self.subTest(endpoint=endpoint), patch.object(Phone, "shell", return_value="PHONE123"):
                phone = Phone("adb", endpoint, "PHONE123")
                self.assertEqual(phone.prefix, ["adb", "-s", endpoint])
                self.assertEqual(phone.hardware, "PHONE123")
            with self.subTest(reassigned=endpoint), patch.object(Phone, "shell", return_value="OTHER"):
                with self.assertRaises(Problem) as error:
                    Phone("adb", endpoint, "PHONE123")
                self.assertEqual(error.exception.code, "device_changed")

    def test_bad_transport_is_rejected_before_adb(self):
        for endpoint in ("", "-d", "phone other"):
            with self.subTest(endpoint=endpoint), patch.object(Phone, "shell") as command:
                with self.assertRaises(Problem) as error:
                    Phone("adb", endpoint, "PHONE123")
                self.assertEqual(error.exception.code, "device_required")
                command.assert_not_called()


if __name__ == "__main__":
    unittest.main()
