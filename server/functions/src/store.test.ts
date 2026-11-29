import { MemoryStore } from "./store.ts";
import { storeContract } from "./store-contract.ts";

storeContract("memory", async () => new MemoryStore());
