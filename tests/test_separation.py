"""CPU-only checks for the offline separation front end. Codex Desktop GPT-6 (gpt-6)."""

import hashlib
import io
from pathlib import Path
import sys
import unittest
from unittest.mock import patch

import numpy as np
import soundfile as sf

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "src"))
import separate


class InputChecks(unittest.TestCase):
    @staticmethod
    def wav(frames=separate.WINDOW, channels=2, rate=separate.RATE, level=0.2):
        # One artificial impulse. No reference recording or GPU required.
        pcm = np.zeros((frames, channels), dtype="float32")
        pcm[0, 0] = level
        buf = io.BytesIO()
        sf.write(buf, pcm, rate, format="WAV", subtype="FLOAT")
        buf.seek(0)
        return buf

    def test_minimum_length(self):
        x = separate.read_mix(self.wav())
        self.assertEqual(x.shape, (separate.WINDOW, 2))
        self.assertAlmostEqual(x[0, 0], 0.2)

    def test_invalid_input(self):
        for change in ({"frames": separate.WINDOW - 1}, {"channels": 1},
                       {"rate": 48_000}, {"level": 0}, {"level": np.nan},
                       {"level": np.inf}, {"level": 20}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                separate.read_mix(self.wav(**change))

    def test_reject_existing_output(self):
        argv = ["separate.py", "input.wav", ".", "--weights", ".", "--lines", "lines"]
        with patch.object(sys, "argv", argv), patch.object(sys, "stderr", io.StringIO()):
            with self.assertRaises(SystemExit) as result:
                separate.arguments()
        self.assertEqual(result.exception.code, 2)

    def test_local_digest_required(self):
        expected = hashlib.sha256(b"expected").hexdigest()
        with patch.dict(separate.PINS, {"test.pt": expected}, clear=True):
            with patch.object(Path, "open", return_value=io.BytesIO(b"expected")):
                separate.check_weights(Path("."))
            with patch.object(Path, "open", return_value=io.BytesIO(b"different")):
                with self.assertRaisesRegex(ValueError, "digest"):
                    separate.check_weights(Path("."))
            with patch.object(Path, "open", side_effect=FileNotFoundError):
                with self.assertRaises(FileNotFoundError):
                    separate.check_weights(Path("."))


if __name__ == "__main__":
    unittest.main()
