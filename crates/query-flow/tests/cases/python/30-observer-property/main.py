from lab import source, sink
from document import Document


def main():
    doc = Document()
    window_titles = []
    doc.listeners.append(lambda t: window_titles.append(f"{t} - Editor"))

    doc.title = source()
    sink("window-title", window_titles[-1])
    sink("previous-title", doc.history[-1])

    doc.title = "Meeting notes"
    sink("current-title", doc.title)
    sink("title-history", doc.history)


main()
