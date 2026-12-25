export interface Transport {
  deliver(to: string, body: string): void;
}

export class MemoryTransport implements Transport {
  outbox: string[] = [];

  deliver(to: string, body: string): void {
    this.outbox.push(`${to}: ${body}`);
  }
}

export class Mailer {
  private transport: Transport;

  constructor(transport: Transport) {
    this.transport = transport;
  }

  sendReset(to: string, link: string): void {
    this.transport.deliver(to, `Reset here: ${link}`);
  }

  sendNotice(to: string): void {
    this.transport.deliver(to, "Your password changed");
  }
}
