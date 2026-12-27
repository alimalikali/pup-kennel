import unittest

from notices import is_allowed


class AllowedLicences(unittest.TestCase):
    def test_one_choice_from_the_list_is_enough(self):
        for expression in [
            "MIT",
            "MIT OR Apache-2.0",
            "Unlicense/MIT",
            "GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0",
            "Apache-2.0 WITH LLVM-exception OR GPL-2.0-only",
            "(MIT OR GPL-3.0-only) AND Unicode-3.0",
            "GPL-2.0-only AND MIT OR ISC",
        ]:
            self.assertTrue(is_allowed(expression), expression)

    def test_every_part_must_be_on_the_list(self):
        for expression in [
            "GPL-3.0-only",
            "AGPL-3.0-or-later OR GPL-3.0-only",
            "MIT AND GPL-3.0-only",
            "(MIT OR Apache-2.0) AND LGPL-3.0-only",
            "MIT AND (GPL-2.0-only OR LGPL-2.1-only)",
            "GPL-2.0-only WITH Classpath-exception-2.0",
            "Proprietary",
            "none",
        ]:
            self.assertFalse(is_allowed(expression), expression)


if __name__ == "__main__":
    unittest.main()
