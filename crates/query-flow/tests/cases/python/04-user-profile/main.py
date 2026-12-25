from dataclasses import dataclass, field, asdict, replace

from lab import source, sink


@dataclass
class Profile:
    username: str
    bio: str = ""
    city: str = "unknown"
    tags: list = field(default_factory=list)

    @property
    def headline(self):
        return f"{self.username} ({self.city})"

    @property
    def summary(self):
        return self.bio[:200] if self.bio else "No bio yet"


def main():
    author = Profile(username="mkline", bio=source())
    reader = Profile(username="jroe")
    author.tags.append("writer")

    sink("author-summary", author.summary)
    sink("author-headline", author.headline)
    sink("reader-summary", reader.summary)

    anonymised = replace(author, bio="[removed]")
    sink("export", asdict(anonymised))


main()
