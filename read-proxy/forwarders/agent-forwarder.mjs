import http from 'node:http';

const upstream = process.env.M365_READ_UPSTREAM ??
  'http://taj2-int-m365-read.saw-taj2.svc.cluster.local:18790';
const allowedHeaders = new Set(['accept', 'prefer', 'consistencylevel']);

const server = http.createServer(async (request, response) => {
  if (!['GET', 'HEAD', 'OPTIONS'].includes(request.method ?? '') ||
      !(request.url === '/v1.0/me' || request.url?.startsWith('/v1.0/me/'))) {
    response.writeHead(403).end();
    return;
  }
  try {
    const headers = new Headers();
    const authorization = request.headers.authorization;
    if (typeof authorization === 'string') {
      headers.set('x-m365-read-bearer', authorization.replace(/^Bearer\s+/i, ''));
    }
    for (const [name, value] of Object.entries(request.headers)) {
      if (allowedHeaders.has(name) && value !== undefined) {
        headers.set(name, Array.isArray(value) ? value.join(', ') : value);
      }
    }
    const upstreamResponse = await fetch(new URL(request.url, upstream), {
      method: request.method,
      headers,
      signal: AbortSignal.timeout(35_000),
    });
    const body = Buffer.from(await upstreamResponse.arrayBuffer());
    response.writeHead(upstreamResponse.status, {
      'content-type': upstreamResponse.headers.get('content-type') ?? 'application/json',
      'content-length': body.length,
    });
    response.end(body);
  } catch {
    response.writeHead(502).end();
  }
});

server.listen(18080, '127.0.0.1', () => {
  console.log('M365 agent forwarder listening on 127.0.0.1:18080');
});
