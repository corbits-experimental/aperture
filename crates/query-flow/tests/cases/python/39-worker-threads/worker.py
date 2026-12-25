def worker(inbox, results, errors):
    while True:
        task = inbox.get()
        if task is None:
            break
        task_id, payload = task
        if payload:
            results[task_id] = payload.upper()
        else:
            errors.append(task_id)
