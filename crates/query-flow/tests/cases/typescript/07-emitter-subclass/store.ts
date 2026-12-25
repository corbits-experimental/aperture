import { EventEmitter } from "node:events";

export class DocumentStore extends EventEmitter {
  private docs = new Map<string, string>();

  save(id: string, text: string): void {
    const existed = this.docs.has(id);
    this.docs.set(id, text);
    this.emit(existed ? "updated" : "created", id, text);
  }
}
