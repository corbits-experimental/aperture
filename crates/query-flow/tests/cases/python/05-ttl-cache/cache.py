import time


class TTLCache:
    def __init__(self, ttl=60, clock=time.monotonic):
        self.ttl = ttl
        self.clock = clock
        self._entries = {}

    def get_or_load(self, key, loader):
        entry = self._entries.get(key)
        if entry is not None:
            stored_at, value = entry
            if self.clock() - stored_at < self.ttl:
                return value
        value = loader(key)
        self._entries[key] = (self.clock(), value)
        return value
