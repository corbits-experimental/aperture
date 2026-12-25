import html
from string import Template

from lab import source, sink

PAGE = Template("<h1>$title</h1><p>$comment</p><footer>$author</footer>")


def render(context):
    values = {"title": "Feedback", "comment": "", "author": "anonymous"}
    values.update(context)
    safe = {key: html.escape(str(value)) for key, value in values.items()}
    return PAGE.substitute(safe)


def main():
    comment = source()
    page = render({"comment": comment, "rating": 5})
    sink("comment-page", page)

    blank = render({"title": "Thanks"})
    sink("blank-page", blank)

    preview = "New comment received" if comment else "Nothing new"
    sink("preview-line", preview)
    sink("plain-format", "%(author)s wrote: %(text)s" % {"author": "guest", "text": comment})


main()
