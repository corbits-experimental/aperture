import { source, sink } from "./lab.ts";
import { describeUpload } from "./paths.ts";

const filename = `${source()}.png`;
const upload = describeUpload("/srv/uploads", "olga", filename);

sink("full", upload.full);
sink("base", upload.base);
sink("dir", upload.dir);
sink("ext", upload.ext);
