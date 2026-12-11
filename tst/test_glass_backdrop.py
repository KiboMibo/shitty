# Copyright (C) 2026 Shitty team
# MIT licensed
# See the file LICENSE.MIT for the full license.

"""R2-test (liquid-glass wave 2). The test-mode dump contract, plan section 5.

`background_blur=` prints the mode's NAME (off/blur/glass), never the numeric
value of the enum behind it - the number is deliberately not a contract and is
free to change. The TOML aliases `true`/`false` print `blur`/`off`, so a config
written while the option was a flag still dumps the mode it means.

test_config.py already pins individual values in individual scenarios (the
glass default, blur from a `true` config, off from the command line). What it
does not pin is the contract as a whole: all three command-line spellings side
by side, the name-not-number shape, and the `false` alias - which had no python
observer at all (R1-test measured the parse unit alone). This is that observer,
through the real binary's OPTIONS protocol rather than a parse unit.
"""

import tempfile
import unittest
from pathlib import Path

from harness import Shitty


def config_home(directory, text):
    home = Path(directory) / "shitty"
    home.mkdir(parents=True)
    (home / "shitty.toml").write_text(text)
    return directory


class BackdropDumpContractTest(unittest.TestCase):
    def test_each_command_line_mode_dumps_its_own_name(self):
        seen = {}
        for mode in ("off", "blur", "glass"):
            with Shitty(
                extra_arguments=("-backgroundBlur", mode, "-backgroundOpacity", "70")
            ) as terminal:
                value = terminal.options()["background_blur"]
            # A name, not a number. The harness keeps a non-numeric field as a
            # string and turns a numeric one into an int, so a dump that
            # reverted to the enum's integer arrives as an int and fails here
            # even before the equality below.
            self.assertIsInstance(value, str)
            self.assertEqual(value, mode)
            seen[mode] = value
        # Premise (F7): the three modes are distinguishable in the dump. A
        # field stuck at one constant cannot equal three different names, so
        # the equalities above already force this - asserting it outright
        # keeps the fixture from going degenerate silently if a later edit
        # collapses the loop.
        self.assertEqual(len(set(seen.values())), 3)

    def test_toml_true_alias_dumps_blur(self):
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "backgroundOpacity = 70\nbackgroundBlur = true\n")
            with Shitty(extra_environment={"XDG_CONFIG_HOME": directory}) as terminal:
                self.assertEqual(terminal.options()["background_blur"], "blur")

    def test_toml_false_alias_dumps_off(self):
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "backgroundOpacity = 70\nbackgroundBlur = false\n")
            with Shitty(extra_environment={"XDG_CONFIG_HOME": directory}) as terminal:
                self.assertEqual(terminal.options()["background_blur"], "off")


if __name__ == "__main__":
    unittest.main()
