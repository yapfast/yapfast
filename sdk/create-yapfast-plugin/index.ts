#!/usr/bin/env bun
import { scaffold } from "@yapfast/sdk/scaffold";
const args = Bun.argv.slice(2);
await scaffold(args.find(arg => arg !== "--js") ?? "my-plugin", args.includes("--js"));
