import tempfile
import unittest
from pathlib import Path
from research import investigate as q


class Queue(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.db = q.connect(Path(tmp.name) / "queue.sqlite")
        self.addCleanup(self.db.close)
        self.db.execute(
            "INSERT INTO tasks(repo,sha,tier,score,title) VALUES('a/b','123',1,20,'fix')"
        )
        self.db.commit()

    def decision(self, **values):
        return dict(
            repo="a/b",
            sha="123",
            reason="The edited file only changed example text.",
            sources=["https://github.com/a/b/commit/123"],
            status="non-behavioral",
            **values,
        )

    def test_reservation(self):
        self.assertEqual(len(q.claim(self.db, "alice", 1)), 1)
        self.assertEqual(q.claim(self.db, "bob", 1), [])
        with self.assertRaises(ValueError):
            q.apply(self.db, self.decision(), "bob")
        self.db.execute("update tasks set expires=0")
        self.db.commit()
        self.assertEqual(len(q.claim(self.db, "bob", 1)), 1)

    def test_history(self):
        with self.db:
            q.apply(self.db, self.decision(), "alice")
            q.apply(self.db, self.decision(), "alice")
        self.assertEqual(self.db.execute("select count(*) from history").fetchone()[0], 1)
        with self.assertRaises(ValueError):
            q.apply(self.db, self.decision() | {"status":"intentional-change"}, "bob")

    def test_multi_revert(self):
        with self.db:
            self.db.execute("update tasks set tier=0")
            self.db.executemany(
                "insert into pairs(repo,sha,original) values('a/b','123',?)",
                [("x",), ("y",)],
            )
        batch = q.claim(self.db,"alice",1)
        self.assertEqual(set(batch[0]["originals"]), {"x","y"})
        q.apply(self.db, self.decision(original="x"), "alice")
        self.assertEqual(self.db.execute("select status from tasks").fetchone()[0],"investigating")
        q.apply(self.db, self.decision(original="y"), "alice")
        self.assertEqual(self.db.execute("select status from tasks").fetchone()[0],"non-behavioral")
