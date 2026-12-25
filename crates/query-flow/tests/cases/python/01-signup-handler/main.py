from lab import source, sink
from validators import clean_email, clean_age


class Request:
    def __init__(self, form, headers):
        self.form = form
        self.headers = headers


def handle_signup(request):
    name = request.form.get("name", "").strip()
    email = clean_email(request.form.get("email", ""))
    age = clean_age(request.form.get("age", "0"))
    agent = request.headers.get("User-Agent", "unknown")
    greeting = f"Welcome aboard, {name.title()}!"
    sink("greeting", greeting)
    sink("email-record", {"email": email, "age": age})
    sink("agent-log", "signup from " + agent)
    return {"status": 201, "message": greeting}


def main():
    req = Request(
        form={"name": source(), "email": "  Dana@Example.org ", "age": "34"},
        headers={"User-Agent": "curl/8.1"},
    )
    response = handle_signup(req)
    sink("response-body", response["message"])


main()
