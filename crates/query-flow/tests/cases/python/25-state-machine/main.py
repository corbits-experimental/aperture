import enum

from lab import source, sink


class State(enum.Enum):
    DRAFT = "draft"
    REVIEW = "review"
    PUBLISHED = "published"


class Article:
    def __init__(self):
        self.state = State.DRAFT
        self.draft = ""
        self.published = ""
        self.reviewer_note = ""

    def edit(self, text):
        self.draft = text

    def submit(self, note="please check"):
        self.state = State.REVIEW
        self.reviewer_note = note

    def publish(self):
        if self.state is not State.REVIEW:
            raise RuntimeError("not in review")
        self.published = self.draft
        self.state = State.PUBLISHED


def main():
    article = Article()
    article.edit(source())
    article.submit()
    article.publish()
    sink("published-body", article.published)
    sink("review-note", article.reviewer_note)

    article.edit("Second edition, work in progress")
    sink("current-draft", article.draft)
    sink("live-body", article.published)


main()
