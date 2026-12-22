"""Run with python -m unittest discover -s tools -p test_perf13.py."""
import unittest

from perf13 import TRACE_FIELDS, parse_trace


class TraceTests(unittest.TestCase):
    def setUp(self):
        self.metrics = [["METRIC", "visit", "8.234", "320000000"]]
        self.row = ["VISIT_TRACE", "1", "2.1", "4", "8.234", "2.2", "3.3",
                    "2", "0", "0", "disk", "4096", "0"]

    def test_visit_correspondence_and_memory(self):
        record, = parse_trace([self.row], self.metrics)
        visit = dict(zip(TRACE_FIELDS[3:], record, strict=True))
        self.assertEqual(visit["working_set_MB"], 320)
        self.assertEqual(visit["source"], "disk")
        self.assertEqual(visit["ready_ms"], "2.1")

    def test_reject_incomplete_or_duplicate_visits(self):
        for rows in ([], [self.row, self.row], [self.row[:2]]):
            with self.assertRaises(ValueError):
                list(parse_trace(rows, self.metrics))

    def test_reject_invalid_phases_and_cache_records(self):
        for index, value in [(1, "2"), (2, "5.0"), (4, "8.235"), (5, "6"),
                             (6, "9"), (10, "unknown"), (11, "-1"), (12, "-1")]:
            row = self.row.copy()
            row[index] = value
            with self.subTest(index=index), self.assertRaises(ValueError):
                list(parse_trace([row], self.metrics))
