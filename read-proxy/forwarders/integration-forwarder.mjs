import fs from 'node:fs';
import http from 'node:http';
import https from 'node:https';

const listenPort = Number(process.env.LISTEN_PORT ?? '18790');
const upstreamServerName = process.env.UPSTREAM_SERVER_NAME ??
  'default--proxy-m365--m365-read.openshell.localhost';
const caFile = process.env.OPEN_SHELL_CA_FILE ??
  `${process.env.HOME}/.local/state/openshell/tls/ca.crt`;
const ca = fs.readFileSync(caFile);
const allowedHeaders = new Set([
  'accept', 'prefer', 'consistencylevel',
]);

const server = http.createServer((request, response) => {
  if (!['GET', 'HEAD', 'OPTIONS'].includes(request.method ?? '') ||
      !(request.url === '/v1.0/me' || request.url?.startsWith('/v1.0/me/'))) {
    response.writeHead(403).end();
    return;
  }
  const dedicatedBearer = request.headers['x-m365-read-bearer'];
  const authorization = request.headers.authorization;
  const match = typeof authorization === 'string' ? /^Bearer\s+(.+)$/i.exec(authorization.trim()) : null;
  const bearer = typeof dedicatedBearer === 'string' ? dedicatedBearer : match?.[1];
  if (!bearer) {
    response.writeHead(401).end();
    return;
  }
  const headers = Object.fromEntries(Object.entries(request.headers).filter(
    ([name, value]) => value !== undefined && allowedHeaders.has(name),
  ));
  headers.host = upstreamServerName;
  headers['x-m365-read-bearer'] = bearer;
  const upstream = https.request({
    hostname: '127.0.0.1',
    port: 17670,
    path: request.url,
    method: request.method,
    servername: upstreamServerName,
    ca,
    headers,
    timeout: 30_000,
  }, upstreamResponse => {
    response.writeHead(upstreamResponse.statusCode ?? 502, upstreamResponse.headers);
    upstreamResponse.pipe(response);
  });
  upstream.on('timeout', () => upstream.destroy(new Error('upstream timeout')));
  upstream.on('error', () => {
    if (!response.headersSent) response.writeHead(502);
    response.end();
  });
  request.pipe(upstream);
});

server.requestTimeout = 35_000;
server.headersTimeout = 10_000;
server.listen(listenPort, '0.0.0.0', () => {
  console.log(`M365 integration forwarder listening on ${listenPort}`);
});
