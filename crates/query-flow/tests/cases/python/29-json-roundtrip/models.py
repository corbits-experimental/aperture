from dataclasses import dataclass


@dataclass
class Order:
    order_id: int
    instructions: str = ""
    internal_note: str = ""

    def to_dict(self):
        return {"id": self.order_id, "instructions": self.instructions}

    @classmethod
    def from_dict(cls, data):
        return cls(
            order_id=data["id"],
            instructions=data.get("instructions", ""),
            internal_note=data.get("internal_note", ""),
        )
