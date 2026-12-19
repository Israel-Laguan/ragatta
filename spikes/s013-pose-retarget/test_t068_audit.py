import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import t068_audit


class T068AuditTests(unittest.TestCase):
    def test_facing_depth_sweep_increases_magnitude(self):
        k3 = [[0.0, 0.0, 0.0]] * 17
        k3[5] = [216.5, 161.5, -0.527]
        k3[6] = [161.0, 153.5, -0.646]
        f05 = abs(t068_audit.facing_from_depth_factor(k3, 0.5))
        f20 = abs(t068_audit.facing_from_depth_factor(k3, 2.0))
        self.assertGreater(f20, f05)

    def test_foreshortening_yaw_bounds(self):
        self.assertEqual(t068_audit.foreshortening_yaw_deg(0.75, 0.75), 0.0)
        self.assertEqual(t068_audit.foreshortening_yaw_deg(0.90, 0.75), 0.0)
        self.assertAlmostEqual(t068_audit.foreshortening_yaw_deg(0.375, 0.75), 60.0, places=2)

    def test_unflip_swap_person(self):
        k2 = [[float(i), 10.0] for i in range(17)]
        k3 = [[float(i), 10.0, -0.5] for i in range(17)]
        sc = [0.1 * i for i in range(17)]
        person = {"keypoints2d": k2, "keypoints3d": k3, "scores": sc}
        out = t068_audit.unflip_swap_person(person, 608)
        # shL (5) and shR (6) swapped, and x -> 608 - x
        self.assertAlmostEqual(out["keypoints2d"][5][0], 608.0 - 6.0)
        self.assertAlmostEqual(out["keypoints2d"][6][0], 608.0 - 5.0)
        self.assertAlmostEqual(out["scores"][5], 0.6)
        self.assertAlmostEqual(out["scores"][6], 0.5)


if __name__ == "__main__":
    unittest.main()
