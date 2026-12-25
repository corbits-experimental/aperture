import { source, sink } from "./lab.ts";
import { Order } from "./order.ts";

const order = new Order();
order.pay(`4000-${source()}`);
const paid = order.snapshot();
order.ship();
const shipped = order.snapshot();

sink("paid-card", paid.card);
sink("shipped-card", shipped.card);
sink("status", shipped.status);
sink("receipt", shipped.receipt);
