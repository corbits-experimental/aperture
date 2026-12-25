import asyncio


async def fetch_profile(user_id, display_name):
    await asyncio.sleep(0.01)
    return {"id": user_id, "name": display_name}


async def fetch_orders(user_id):
    await asyncio.sleep(0)
    return [{"owner": user_id, "total": 12.5}]
