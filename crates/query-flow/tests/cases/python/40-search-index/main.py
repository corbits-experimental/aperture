from lab import source, sink
from index import Index
from snippets import highlight, count_hits


def main():
    public = Index()
    private = Index()
    public.add("readme", "Install with the setup script")
    private.add("memo", "Launch plan: " + source())

    hits = private.search("launch")
    sink("private-result", highlight(private.documents[hits[0]], "launch"))
    sink("public-result", [public.documents[d] for d in public.search("setup")])
    sink("private-store", private.documents)
    sink("hit-count", count_hits(private, "plan"))


main()
