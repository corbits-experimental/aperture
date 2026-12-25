class BatchWriter:
    def __init__(self, flush_to, batch_size=10):
        self.flush_to = flush_to
        self.batch_size = batch_size
        self.buffer = []

    def write(self, record):
        self.buffer.append(record)
        if len(self.buffer) >= self.batch_size:
            self.flush()

    def flush(self):
        if self.buffer:
            self.flush_to(tuple(self.buffer))
            self.buffer = []

    def __enter__(self):
        return self

    def __exit__(self, exc_type, exc, tb):
        self.flush()
        return False
