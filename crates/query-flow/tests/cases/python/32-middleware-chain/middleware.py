def compose(handler, layers):
    for layer in reversed(layers):
        handler = layer(handler)
    return handler


def attach_request_id(next_handler):
    def handle(request):
        return next_handler({**request, "request_id": "req-1"})

    return handle


def scrub_authorization(next_handler):
    def handle(request):
        headers = dict(request["headers"])
        headers.pop("authorization", None)
        return next_handler({**request, "headers": headers})

    return handle


def log_requests(log):
    def layer(next_handler):
        def handle(request):
            log.append(f"{request['request_id']} headers={request['headers']}")
            return next_handler(request)

        return handle

    return layer
