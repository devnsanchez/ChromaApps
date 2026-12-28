// Isolated JSON-RPC fixture. Only the read-only discovery sequence is accepted.
const assert = require("node:assert/strict");
const input = require("node:readline").createInterface({input:process.stdin});
const sequence = ["initialize","notifications/initialized","rustpilot_status","rustpilot_catalog"];
const idle = {waiting:false,dialog:false,auto:false,synapse:false,streaming:false,
  indicator:false,assignments:false,shortcuts:false,measuring:false,analog_active:false};
input.on("line", line => {
  const {jsonrpc,id,method,params} = JSON.parse(line);
  assert.equal(jsonrpc,"2.0");
  const name = method === "tools/call" ? params.name : method;
  assert.equal(name, sequence.shift() ?? "rustsynapse_read");
  if (name === "notifications/initialized") return;
  let result;
  if (name === "initialize") {
    result = {protocolVersion:params.protocolVersion,serverInfo:{name:"rustpilot"}};
  } else {
    const [args,data] = {
      rustpilot_status:[{app:"rustsynapse"},{online:true,app:"rustsynapse"}],
      rustpilot_catalog:[{app:"rustsynapse",action:"state"},{name:"state",write:false}],
      rustsynapse_read:[{action:"state"},idle],
    }[name];
    assert.deepEqual(params.arguments,args);
    result = {isError:false,structuredContent:{data}};
  }
  process.stdout.write(JSON.stringify({jsonrpc,id,result}) + "\n");
});
