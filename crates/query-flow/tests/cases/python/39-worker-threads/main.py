import queue
import threading

from lab import source, sink
from worker import worker


def main():
    inbox = queue.Queue()
    results, errors = {}, []
    thread = threading.Thread(target=worker, args=(inbox, results, errors))
    thread.start()

    for task in [("t1", source()), ("t2", "ping"), ("t3", "")]:
        inbox.put(task)
    inbox.put(None)
    thread.join()

    sink("task-one", results["t1"])
    sink("task-two", results["t2"])
    sink("failed-tasks", errors)


main()
