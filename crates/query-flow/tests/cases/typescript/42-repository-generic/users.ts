import { Repository } from "./repository.ts";

export type User = { id: string; email: string; displayName: string };

export class UserRepository extends Repository<User> {
  displayNames(): string[] {
    return this.all().map((u) => u.displayName);
  }

  emails(): string[] {
    return this.all().map((u) => u.email);
  }
}
