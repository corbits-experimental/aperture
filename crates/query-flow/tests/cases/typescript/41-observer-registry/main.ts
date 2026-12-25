import { source, sink } from "./lab.ts";

type Listener = (value: string) => void;

class Topic {
  private listeners = new Set<Listener>();

  subscribe(listener: Listener): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  publish(value: string): void {
    for (const listener of this.listeners) listener(value);
  }
}

const topic = new Topic();
const early: string[] = [];
const late: string[] = [];

const unsubscribe = topic.subscribe((v) => early.push(v));
topic.publish("boot");
unsubscribe();
topic.subscribe((v) => late.push(v));
topic.publish(source());

sink("late", late.join(","));
sink("early", early.join(","));
