import asyncio

from lab import source, sink
from services import fetch_profile, fetch_orders


async def build_dashboard(user_id, display_name):
    profile, orders = await asyncio.gather(
        fetch_profile(user_id, display_name),
        fetch_orders(user_id),
    )
    return profile, orders


async def main():
    profile, orders = await build_dashboard(12, source())
    sink("profile-name", profile["name"])
    sink("order-list", orders)

    queue = asyncio.Queue()
    await queue.put(profile["name"])
    await queue.put("system")
    first = await queue.get()
    second = await queue.get()
    sink("queue-first", first)
    sink("queue-second", second)


asyncio.run(main())
