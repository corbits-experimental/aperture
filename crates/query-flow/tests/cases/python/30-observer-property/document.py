class Document:
    def __init__(self):
        self._title = "Untitled"
        self.history = []
        self.listeners = []

    @property
    def title(self):
        return self._title

    @title.setter
    def title(self, value):
        self.history.append(self._title)
        self._title = value.strip()
        for listener in self.listeners:
            listener(self._title)
