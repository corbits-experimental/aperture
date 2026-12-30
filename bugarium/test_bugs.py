import json
import sqlite3
import tempfile
import unittest
from pathlib import Path
import bugs
from research.hunt import classify


class Catalog(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.db = sqlite3.connect(":memory:")
        self.addCleanup(self.db.close)
        self.db.executescript(
            "PRAGMA foreign_keys=ON;" + (bugs.ROOT / "schema.sql").read_text()
        )
        self.file = Path(self.tmp.name) / "empty-list.json"
        self.record = dict(
            id=self.file.stem, repo="example/list", title="Empty list",
            description="Reading the first element fails on an empty list.",
            invariant="An empty list is valid.", counterfactual="Test with no rows.",
            quality="reported", reproduction="Synthetic test fixture.",
            tags=["mechanism:bounds", "family:input"],
            evidence=[dict(role="report", url="https://github.com/example/list/issues/1",
                           label="Empty input")],
            snippets=[dict(path="list.py", revision="a" * 40, code="return rows[0]")],
        )

    def insert(self):
        self.file.write_text(json.dumps(self.record))
        bugs.add(self.db, self.file)

    def test_browser(self):
        self.insert()
        row = self.db.execute(
            "SELECT tags,evidence,snippets FROM browser_cases"
        ).fetchone()
        self.assertEqual(set(row[0].split()), set(self.record["tags"]))
        self.assertEqual(json.loads(row[1]), self.record["evidence"])
        self.assertEqual(json.loads(row[2]), self.record["snippets"])

    def test_external_scheme(self):
        self.record["evidence"][0]["url"] = "file:///etc/hosts"
        with self.assertRaises(ValueError):
            self.insert()

    def test_unpinned(self):
        self.record["snippets"][0]["revision"] = "main"
        with self.assertRaises(ValueError):
            self.insert()

    def test_tags(self):
        self.record["tags"] = []
        with self.assertRaises(ValueError):
            self.insert()

    def test_related(self):
        self.insert()
        with self.assertRaises(sqlite3.IntegrityError):
            self.db.execute(
                "INSERT INTO related VALUES(?,'same-mechanism','unknown')", (self.file.stem,)
            )

    def test_ranking(self):
        row = classify(
            "fix: regression introduced by #123",
            "Revert the change. Regression test fails before.",
        )
        self.assertEqual(row[:3], [1, 1, 1])
        self.assertIn("#123", json.loads(row[-1])["predecessor"])
        self.assertEqual(classify("docs", "- [ ] regression test")[-2], 0)
