import heapq
import itertools
from dataclasses import dataclass


@dataclass
class Job:
    kind: str
    payload: str
    priority: int = 10


class JobQueue:
    def __init__(self):
        self._heap = []
        self._counter = itertools.count()
        self.history = []

    def push(self, job):
        heapq.heappush(self._heap, (job.priority, next(self._counter), job))

    def pop(self):
        _, _, job = heapq.heappop(self._heap)
        self.history.append(job.payload)
        return job
