from collections import defaultdict


class Index:
    def __init__(self):
        self.documents = {}
        self.terms = defaultdict(set)

    def add(self, doc_id, text):
        self.documents[doc_id] = text
        for word in text.lower().split():
            self.terms[word.strip(":,.")].add(doc_id)

    def search(self, term):
        return sorted(self.terms.get(term.lower(), ()))
