from lab import source, sink
from middleware import compose, attach_request_id, scrub_authorization, log_requests


def main():
    log = []

    def endpoint(request):
        sink("endpoint-body", request["body"])
        sink("endpoint-auth", request["headers"].get("authorization", ""))
        return {"status": 200, "request_id": request["request_id"], "received": request["body"]}

    app = compose(endpoint, [attach_request_id, scrub_authorization, log_requests(log)])
    token = source()
    original = {"headers": {"authorization": token}, "body": f"token={token}"}
    response = app(original)

    sink("access-log", log)
    sink("response", response)


main()
