export class Order {
  status: "draft" | "paid" | "shipped" = "draft";
  private card = "";
  private receipt = "";

  pay(card: string): void {
    this.card = card;
    this.receipt = `charged card ending ${card.slice(-4)}`;
    this.status = "paid";
  }

  ship(): void {
    this.card = "";
    this.status = "shipped";
  }

  snapshot(): { status: string; card: string; receipt: string } {
    return { status: this.status, card: this.card, receipt: this.receipt };
  }
}
