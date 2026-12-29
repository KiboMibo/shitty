# Copyright (C) 2026 Shitty team
# MIT licensed
# See the file LICENSE.MIT for the full license.

import os
import re
import signal
import subprocess
import tempfile
import time
import unittest
from pathlib import Path

from harness import ROOT, SHITTY, Shitty, run_startup_failure


def print_config(binary):
    """-printConfig, with the developer's real ~/.config kept out.

    The same way harness.py keeps it out of every other run: the option
    reads the config before it prints, and a key that config holds which
    the binary does not know lands on stderr as a warning - which is
    exactly the stderr the tests below assert is empty. Measured on a
    machine whose ~/.config/shitty/shitty.toml carried such a key.
    """
    environment = os.environ.copy()
    environment["XDG_CONFIG_HOME"] = "/nonexistent"
    return subprocess.run(
        [str(binary), "-printConfig"], capture_output=True, env=environment
    )


EXAMPLE_CONFIG = ROOT / "bin" / "st" / "shitty.toml"


def config_home(directory, text):
    home = Path(directory) / "shitty"
    home.mkdir(parents=True)
    (home / "shitty.toml").write_text(text)
    return directory


def wait_for(expected, read):
    deadline = time.monotonic() + 2
    while True:
        value = read()
        if value == expected:
            return
        if time.monotonic() >= deadline:
            raise AssertionError(f"expected {expected!r}, got {value!r}")
        time.sleep(0.01)


class ConfigFileTest(unittest.TestCase):
    def test_example_config_is_accepted_by_the_application(self):
        result = run_startup_failure(
            extra_arguments=("-config", EXAMPLE_CONFIG, "-version")
        )
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stderr, b"")

        with Shitty(pin_vga=False, extra_arguments=("-config", EXAMPLE_CONFIG)) as terminal:
            options = terminal.options()
            self.assertEqual(options["fontsize"], 15)
            # T8: the file stopped assigning fg, bg and cr and started
            # assigning colorScheme instead, so these three now read back
            # the named scheme's own colors. Asserted anyway, and against
            # literals: it is the one place the whole path - example
            # config, colorScheme lookup, palette, dump - is walked end
            # to end, and a file that had lost the key would answer with
            # the *other* scheme's colors rather than with nothing.
            self.assertEqual(options["fg"], 0xCDD6F4)
            self.assertEqual(options["bg"], 0x1E1E2E)
            self.assertEqual(options["cr"], 0xCDD6F4)

    def test_print_config_writes_the_example_config(self):
        """-printConfig, against the file it is embedded from.

        Byte for byte, which is the whole design of the option: the
        printed file *is* bin/st/shitty.toml, embedded at build time, so
        a default edited in one place and forgotten in the other cannot
        exist. A generator reading optionsTable would need this check to
        hold it honest; embedding makes it a tautology worth asserting
        once, because the day someone replaces the embedding with a
        generator it stops being one.
        """
        result = print_config(SHITTY)
        self.assertEqual(result.returncode, 0)
        self.assertEqual(result.stderr, b"")
        # The premise: an option that printed nothing would pass a
        # comparison against an empty file, and Brand::generic() really
        # does return an empty config.
        self.assertGreater(len(result.stdout), 4000)
        self.assertEqual(result.stdout, EXAMPLE_CONFIG.read_bytes())

    def test_print_config_output_starts_the_terminal(self):
        # The claim the option makes in its own help text: redirect it
        # into the config path and the terminal comes up on it. Written
        # to a real file rather than piped, because that is what a user
        # does with it.
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "printed.toml"
            printed = print_config(SHITTY).stdout
            path.write_bytes(printed)

            result = run_startup_failure(
                extra_arguments=("-config", path, "-version")
            )
            self.assertEqual(result.returncode, 0)
            self.assertEqual(result.stderr, b"")

            # Started, and started on the same values the defaults give:
            # a config the parser accepted while ignoring every key would
            # pass the check above.
            with Shitty(pin_vga=False, extra_arguments=("-config", path)) as terminal:
                options = terminal.options()
                self.assertEqual(options["fontsize"], 15)
                self.assertEqual(options["background_opacity"], 60)
                self.assertEqual(options["background_blur"], "glass")
                # The example leaves tabs and panes to the table defaults,
                # on on every platform.
                self.assertEqual(options["sidebar_tabs"], 1)
                self.assertEqual(options["panes"], 1)
                self.assertEqual(options["pane_divider_color"], 0x00CD00)

    def test_example_config_documents_every_public_cli_option(self):
        listed = set()
        for argument in ("-help", "-listres"):
            result = run_startup_failure(extra_arguments=(argument,))
            self.assertEqual(result.returncode, 0)
            listed.update(
                match.decode()
                for match in re.findall(rb"^  -([^ ]+)", result.stdout, re.MULTILINE)
            )

        documented = {}
        for line in EXAMPLE_CONFIG.read_text().splitlines():
            if not line.startswith("# CLI: -"):
                continue
            syntax, separator, description = line.partition(" — ")
            self.assertEqual(separator, " — ", line)
            self.assertTrue(description, line)
            name = syntax.removeprefix("# CLI: -").split()[0]
            self.assertNotIn(name, documented, f"duplicate documentation for -{name}")
            documented[name] = description

        self.assertSetEqual(set(documented), listed)

    def test_import_loads_other_files_with_the_importer_on_top(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "themes").mkdir()
            (root / "themes" / "base.toml").write_text(
                'border = "7"\n'
                'fontsize = "18"\n'
            )
            (root / "themes" / "accent.toml").write_text(
                'border = "8"\n'
                'fontsize = "19"\n'
            )
            (root / "main.toml").write_text(
                'import = ["themes/base.toml", "themes/accent.toml"]\n'
                'fontsize = "23"\n'
            )
            with Shitty(
                pin_border=False,
                extra_arguments=("-config", root / "main.toml")
            ) as terminal:
                options = terminal.options()
                # A later import overrides an earlier one, and the
                # importing file overrides them all.
                self.assertEqual(options["border"], 8)
                self.assertEqual(options["fontsize"], 23)

    def test_import_nests_and_expands_home(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "inner.toml").write_text('border = "5"\n')
            (root / "middle.toml").write_text(
                'import = "~/inner.toml"\n'
                'fontsize = "21"\n'
            )
            (root / "main.toml").write_text('import = ["middle.toml"]\n')
            with Shitty(
                pin_border=False,
                extra_arguments=("-config", root / "main.toml"),
                extra_environment={"HOME": str(root)},
            ) as terminal:
                options = terminal.options()
                self.assertEqual(options["border"], 5)
                self.assertEqual(options["fontsize"], 21)

    def test_import_of_a_missing_file_fails_startup(self):
        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "main.toml"
            config.write_text('import = ["nowhere.toml"]\n')
            result = run_startup_failure(
                extra_arguments=("-config", config)
            )
            self.assertEqual(result.returncode, 255)
            self.assertIn(b"config import: cannot open", result.stdout)

    def test_import_loop_hits_the_depth_limit(self):
        with tempfile.TemporaryDirectory() as directory:
            config = Path(directory) / "main.toml"
            config.write_text('import = ["main.toml"]\n')
            result = run_startup_failure(
                extra_arguments=("-config", config)
            )
            self.assertEqual(result.returncode, 255)
            self.assertIn(b"nest deeper", result.stdout)

    def test_option_comes_from_the_default_config_path(self):
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "fontsize = 33\n")
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 33)

    def test_command_line_beats_the_config(self):
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "fontsize = 33\n")
            environment = {"XDG_CONFIG_HOME": directory}
            arguments = ("-fontsize", "22")
            with Shitty(extra_environment=environment, extra_arguments=arguments) as terminal:
                self.assertEqual(terminal.font_state()[0], 22)

    def test_quick_and_transparent_titlebar_take_their_defaults(self):
        # T8 split the pair: quick is still off, the titlebar is not.
        # Both are asserted, which is what keeps this from passing on a
        # dump that answered a constant to every key.
        with Shitty() as terminal:
            options = terminal.options()
            self.assertEqual(options["quick"], 0)
            self.assertEqual(options["transparent_titlebar"], 1)

    def test_quick_and_transparent_titlebar_come_from_the_config(self):
        # Exercises the wiring options_ut.cpp cannot: config -> Options ->
        # application.cpp's WindowOptions -> composer.opts -> the OPTIONS
        # protocol in test_mode.cpp.
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "quick = true\ntransparentTitlebar = true\n")
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                options = terminal.options()
                self.assertEqual(options["quick"], 1)
                self.assertEqual(options["transparent_titlebar"], 1)

    def test_translucency_defaults_to_glass_over_a_translucent_window(self):
        # T8 turned this pair around: it used to promise the solid
        # window upstream draws, and now promises the translucent one
        # this fork ships. Both halves, for the reason the options_ut
        # twin gives - an opacity below 100 with no backdrop shows the
        # desktop raw, and a backdrop at 100 is what the startup warning
        # exists for, so either half alone is satisfiable by an accident.
        with Shitty() as terminal:
            options = terminal.options()
            self.assertEqual(options["background_opacity"], 60)
            self.assertEqual(options["background_blur"], "glass")

    def test_translucency_comes_from_the_config(self):
        # The wiring options_ut.cpp cannot reach: config -> Options ->
        # composer.opts -> the OPTIONS protocol. Until F10 the protocol
        # did not carry these two at all, so nothing in the black box
        # could tell a value that arrived from one that was dropped on
        # the way - in a wave whose result is otherwise judged by eye,
        # which is the worst place to have no machine-readable check.
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "backgroundOpacity = 40\nbackgroundBlur = true\n")
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                options = terminal.options()
                self.assertEqual(options["background_opacity"], 40)
                self.assertEqual(options["background_blur"], "blur")

    def test_the_command_line_beats_a_configured_opacity(self):
        # The other half of the same wiring: a value that arrives late.
        # Without this, a protocol key wired to a constant would pass the
        # test above.
        #
        # `-backgroundBlur off` and not `+backgroundBlur`: T1 turned the
        # option into one that takes a value, and the '+' form it used to
        # accept is now refused outright. The config below spells the key
        # the old way on purpose - `true` survives as an alias, so this
        # pair also pins that a config written while it was a flag still
        # starts, and that the command line still wins over it.
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "backgroundOpacity = 40\nbackgroundBlur = true\n")
            environment = {"XDG_CONFIG_HOME": directory}
            arguments = ("-backgroundOpacity", "70", "-backgroundBlur", "off")
            with Shitty(extra_environment=environment, extra_arguments=arguments) as terminal:
                options = terminal.options()
                self.assertEqual(options["background_opacity"], 70)
                self.assertEqual(options["background_blur"], "off")

    def test_blur_without_translucency_warns_and_still_starts(self):
        # F10. Blur over an opaque background draws nothing, on purpose -
        # but silence left the user with an option that appeared broken.
        # The line has to name the way out, not merely report the fact.
        with tempfile.TemporaryDirectory() as directory:
            # T8: opacity has to be asked for now. The default is 60,
            # and the warning this test is about is precisely the one
            # that is *not* due at 60 - so the config states the 100 it
            # used to inherit.
            config_home(directory, "backgroundBlur = true\nbackgroundOpacity = 100\n")
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment, capture_stderr=True) as terminal:
                # A warning and not a refusal: the terminal is up, and it
                # kept the option it warned about.
                self.assertEqual(terminal.options()["background_blur"], "blur")
            stderr = terminal.stderr_text()
            self.assertIn(b"-backgroundBlur", stderr)
            # The actionable half: which other option to reach for.
            self.assertIn(b"-backgroundOpacity", stderr)

    def test_the_backdrop_warning_speaks_of_showing_and_covers_both_modes(self):
        # R1-test. Two unobserved halves of one line. The wording moved
        # from "nothing to blur" to "nothing to show" when the option
        # grew a glass mode - blurring is the wrong verb for glass - and
        # the only assertions on this message were the two option names,
        # which survive any rewording, the old one included. And the
        # warning was proved for one mode only: a gate written
        # `== BackdropMode::Blur` would leave glass silent and redden
        # nothing.
        #
        # The dump assertion carries a third unobserved place with it.
        # "glass" is a name backdropModeName() alone decides, and until
        # now no test asked for it: the mode could have printed back as
        # "blur" all the way to the eye.
        for mode in ("blur", "glass"):
            with self.subTest(mode=mode):
                with tempfile.TemporaryDirectory() as directory:
                    # T8: 100 stated rather than inherited, the same as
                    # the test above. The premise below - that the
                    # warning was said at all - is what this line makes
                    # true again.
                    config_home(directory, f'backgroundBlur = "{mode}"\nbackgroundOpacity = 100\n')
                    environment = {"XDG_CONFIG_HOME": directory}
                    with Shitty(extra_environment=environment, capture_stderr=True) as terminal:
                        self.assertEqual(terminal.options()["background_blur"], mode)
                    stderr = terminal.stderr_text()
                    # The premise. Every assertion below is about the
                    # shape of a warning, and all of them pass on an
                    # empty stderr - which is the failure they exist to
                    # catch. The config above states an opacity of 100,
                    # so the warning is due; that it was said at all is asserted
                    # before anything about how it was said.
                    self.assertIn(b"-backgroundBlur", stderr)
                    self.assertIn(b"has nothing to show", stderr)
                    self.assertNotIn(b"to blur", stderr)

    def test_a_translucent_background_leaves_the_blur_warning_unsaid(self):
        # The control. Without it the assertions above would pass just as
        # well against a build that warns on every start.
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "backgroundBlur = true\nbackgroundOpacity = 55\n")
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment, capture_stderr=True) as terminal:
                self.assertEqual(terminal.options()["background_opacity"], 55)
            self.assertNotIn(b"-backgroundBlur", terminal.stderr_text())

    def test_explicit_config_path_is_honored(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "own.toml"
            path.write_text("fontsize = 44\n")
            with Shitty(extra_arguments=("-config", path)) as terminal:
                self.assertEqual(terminal.font_state()[0], 44)

    def test_missing_explicit_config_fails_startup(self):
        result = run_startup_failure(extra_arguments=("-config", "/nonexistent/st.toml"))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn(b"-config", result.stdout + result.stderr)

    def test_broken_config_warns_but_the_terminal_starts(self):
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "fontsize = 33\nboldColors = ???\n")
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 33)

    def test_hostile_config_shapes_warn_but_the_terminal_starts(self):
        # Every rejected TOML shape in one file: dotted keys, a list for
        # a scalar option, a scalar for a list option, non-string list
        # entries, inline tables, and an unterminated dollar expansion.
        text = (
            "a.b = 1\n"
            "fontsize = [1, 2]\n"
            "font = 'One Lone Face'\n"
            "font = [1, 2]\n"
            "border = {x = 1}\n"
            "title = 'tail dollar $'\n"
            "fontsize = 34\n"
        )
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, text)
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 34)

    def test_unknown_keys_and_tables_are_ignored(self):
        text = "nonsense = 1\n[section]\nx = 2\n"
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, "fontsize = 33\n" + text)
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 33)

    def test_typed_values_parse_alongside_the_applied_one(self):
        text = "boldColors = false\nborder = 7\ntitle = 'from config'\nfontsize = 27\n"
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, text)
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(pin_border=False, extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 27)

    def test_environment_expands_in_the_config_body(self):
        text = "fontsize = ${SHITTY_TEST_WANTED_SIZE}\ntitle = '${HOME} of ${NO_SUCH_VARIABLE}'\n"
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, text)
            environment = {
                "XDG_CONFIG_HOME": directory,
                "SHITTY_TEST_WANTED_SIZE": "31",
            }
            with Shitty(extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 31)

    def test_font_list_is_accepted(self):
        text = 'font = ["Test Font", "Fallback Font"]\nfontsize = 21\n'
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, text)
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(extra_environment=environment) as terminal:
                self.assertEqual(terminal.font_state()[0], 21)

    def test_uri_scheme_list_comes_from_the_config(self):
        text = 'uriScheme = ["gemini"]\n'
        control = 2
        with tempfile.TemporaryDirectory() as directory:
            config_home(directory, text)
            environment = {"XDG_CONFIG_HOME": directory}
            with Shitty(columns=64, rows=1, extra_environment=environment) as terminal:
                uri = b"gemini://example.test"
                terminal.write(uri + b" https://example.test")
                terminal.pointer(2 + 4, 2, modifiers=control)
                self.assertEqual(terminal.desktop_state()["icon"], 1)
                terminal.pointer(2 + len(uri) + 5, 2, modifiers=control)
                self.assertEqual(terminal.desktop_state()["icon"], 0)

    def test_sigusr1_reloads_the_snapshot_and_reapplies_vterm_state(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "live.toml"
            path.write_text("fontsize = 17\nborder = 3\ntitle = 'first'\n")
            with Shitty(pin_border=False, extra_arguments=("-config", path)) as terminal:
                self.assertEqual(terminal.font_state()[0], 17)
                self.assertEqual(terminal.window_title(), "first")

                path.write_text(
                    "fontsize = 23\n"
                    "border = 9\n"
                    "title = 'second'\n"
                    "remap = ['ctrl+b=ctrl+d']\n"
                )
                os.kill(terminal.process.pid, signal.SIGUSR1)

                wait_for(23, lambda: terminal.font_state()[0])
                self.assertEqual(terminal.font_state()[-1], 9)
                wait_for("second", terminal.window_title)
                terminal.layout_key("B", "b", "b", modifiers=2)
                self.assertEqual(terminal.read_input(), b"\x04")

                terminal.write(b"\x1b]2;runtime\x07")
                self.assertEqual(terminal.window_title(), "runtime")

                # A reload is an explicit reapplication, not an old/new
                # diff. The unchanged file therefore resets runtime Vterm
                # overrides to the configured snapshot too.
                os.kill(terminal.process.pid, signal.SIGUSR1)
                wait_for("second", terminal.window_title)


    def test_import_accepts_an_absolute_path(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "inner.toml").write_text('border = "5"\n')
            (root / "main.toml").write_text(
                f'import = ["{root / "inner.toml"}"]\nfontsize = "21"\n'
            )
            with Shitty(
                pin_border=False,
                extra_arguments=("-config", root / "main.toml")
            ) as terminal:
                options = terminal.options()
                self.assertEqual(options["border"], 5)
                self.assertEqual(options["fontsize"], 21)


    def test_a_reload_that_cannot_reopen_the_font_still_applies_geometry(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "live.toml"
            path.write_text("border = 3\n")
            with Shitty(pin_border=False, extra_arguments=("-config", path)) as terminal:
                path.write_text("border = 9\n")
                terminal.fail_next_font_change()
                os.kill(terminal.process.pid, signal.SIGUSR1)
                wait_for(9, lambda: terminal.options()["border"])
                terminal.write(b"still alive")
                self.assertTrue(
                    terminal.snapshot().lines[0].startswith("still alive")
                )


    def test_a_reload_that_fails_to_load_keeps_the_running_config(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "live.toml"
            path.write_text("border = 3\n")
            with Shitty(pin_border=False, extra_arguments=("-config", path)) as terminal:
                path.write_text('import = ["nowhere.toml"]\nborder = 9\n')
                os.kill(terminal.process.pid, signal.SIGUSR1)
                time.sleep(0.3)
                terminal.pump()
                self.assertEqual(terminal.options()["border"], 3)
                path.write_text("border = 7\n")
                os.kill(terminal.process.pid, signal.SIGUSR1)
                wait_for(7, lambda: terminal.options()["border"])


if __name__ == "__main__":
    unittest.main()
