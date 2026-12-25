export abstract class Formatter {
  format(user: string, message: string): string {
    return `${this.prefix(user)} ${this.body(message)}`;
  }

  protected prefix(user: string): string {
    return `[${user}]`;
  }

  protected abstract body(message: string): string;
}

export class PlainFormatter extends Formatter {
  protected body(message: string): string {
    return message.trim();
  }
}

export class RedactingFormatter extends Formatter {
  protected body(_message: string): string {
    return "***";
  }
}
