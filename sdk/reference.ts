// Use the SDK's exact entry points. TypeDoc's glob discovery currently
// relies on a private minimatch API removed in v11.
import { resolve } from "node:path";
import { Application } from "typedoc";
import ts from "typescript";
import config from "./tsconfig.json";

const app = await Application.bootstrap({
    name: "Yapfast plugin SDK",
    readme: resolve("README.md"),
    disableSources: true,
    searchInComments: true,
}, []);
const files = ["index.ts", "testing.ts"];
const { options } = ts.convertCompilerOptionsFromJson(config.compilerOptions, process.cwd());
const program = ts.createProgram(files, options);
const project = app.converter.convert(files.map(file => ({
    displayName: file === "index.ts" ? "@yapfast/sdk" : "@yapfast/sdk/testing",
    program,
    sourceFile: program.getSourceFile(file)!,
})));
app.validate(project);
await app.generateDocs(project, resolve("../target/sdk-docs"));
if (app.logger.hasErrors() || app.logger.hasWarnings()) process.exitCode = 1;
