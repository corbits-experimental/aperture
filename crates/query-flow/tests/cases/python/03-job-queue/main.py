from lab import source, sink
from jobqueue import Job, JobQueue


def main():
    queue = JobQueue()
    queue.push(Job("resize", "thumbnail.png", priority=5))
    queue.push(Job("email", source(), priority=1))
    queue.push(Job("cleanup", "/var/cache", priority=9))

    first = queue.pop()
    sink("first-payload", first.payload)
    second = queue.pop()
    sink("second-payload", second.payload)

    handled = [job.kind for job in (first, second)]
    sink("handled-kinds", ",".join(handled))
    sink("history", queue.history)


main()
