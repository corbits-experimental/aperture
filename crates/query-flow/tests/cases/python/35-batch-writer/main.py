from lab import source, sink
from writer import BatchWriter


def main():
    stored = []
    with BatchWriter(stored.append, batch_size=2) as writer:
        writer.write("boot")
        writer.write("configure")
        writer.write(source())
        sink("after-first-flush", stored)
        sink("pending-buffer", writer.buffer)
        writer.write("shutdown")

    sink("second-batch", stored[1])
    sink("first-batch", stored[0])


main()
