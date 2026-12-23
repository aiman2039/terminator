import tempfile
import base64
import unittest
from pathlib import Path
from appcast import SPARKLE, appcast


class AppcastTests(unittest.TestCase):
    def test_feed_binds_version_platform_installer_and_signature(self):
        with tempfile.TemporaryDirectory() as directory:
            installer = Path(directory) / "terminator-v1.2.3-x86_64-pc-windows-msvc-setup.exe"
            installer.write_bytes(b"test installer")
            signed_bytes = base64.b64encode(bytes(64)).decode("ascii")
            signature = f'sparkle:edSignature="{signed_bytes}" length="{installer.stat().st_size}"'
            tree = appcast(installer, "v1.2.3", "aiman2039/terminator", signature)
            enclosure = tree.find("./channel/item/enclosure")
            self.assertEqual(enclosure.get(f"{{{SPARKLE}}}version"), "1.2.3")
            self.assertEqual(enclosure.get(f"{{{SPARKLE}}}os"), "windows-x64")
            self.assertEqual(enclosure.get(f"{{{SPARKLE}}}edSignature"), signed_bytes)
            self.assertTrue(enclosure.get("url").endswith(f"/v1.2.3/{installer.name}"))
            self.assertIn("/RELAUNCH=1", enclosure.get(f"{{{SPARKLE}}}installerArguments"))
            for bad in ['length="14"', 'sparkle:edSignature="x" length="999"',
                        f'sparkle:edSignature="bad" length="{installer.stat().st_size}"']:
                with self.assertRaises(ValueError):
                    appcast(installer, "v1.2.3", "aiman2039/terminator", bad)
            with self.assertRaises(ValueError):
                appcast(installer, "v1.2.3/other", "aiman2039/terminator", signature)


if __name__ == "__main__":
    unittest.main()
