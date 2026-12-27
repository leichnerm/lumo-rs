// Probe the visualizer handshake used by sendspin-rs 0.4.0 on a trusted LAN.
// No audio role, playback commands, credential handling or raw message logging.
import { isIPv4 } from 'node:net'

const host = process.argv[2]
if (!isIPv4(host) || !/^(127\.|10\.|192\.168\.|172\.(1[6-9]|2\d|3[01])\.)/.test(host)) {
  throw new Error('Provide a private IPv4 address or loopback')
}
const continuous = process.argv[3] === '--watch'
const seconds = continuous ? 10 : Number(process.argv[3] ?? 10)
if (!Number.isInteger(seconds) || seconds < 1 || seconds > 180) throw new Error('Use --watch or a duration of 1–180 seconds')
const role = 'visualizer@v1'
const counts = { loudness: 0, spectrum: 0, beat: 0, peak: 0 }
const spectrum = { n_disp_bins: 32, scale: 'log', f_min: 40, f_max: 16000 }
const request = { types: Object.keys(counts), rate_max: 20, spectrum }

let delay = 1000
function connect() {
  const socket = new WebSocket(`ws://${host}:8927/sendspin`)
  socket.binaryType = 'arraybuffer'
  const send = (type, payload) => socket.send(JSON.stringify({ type, payload }))
  let accepted = false
  const timeout = setTimeout(() => socket.close(), seconds * 1000)
  socket.onopen = () => send('client/hello', {
    client_id: 'lumo-visualizer-probe', name: 'Lumo Probe', version: 1,
    supported_roles: [role], [role + '_support']: { buffer_capacity: 8192, ...request },
    device_info: { product_name: 'Lumo Probe', manufacturer: 'Lumo' }
  })
  socket.onmessage = ({ data }) => {
    if (typeof data !== 'string') {
      const kind = { 16: 'loudness', 17: 'beat', 19: 'spectrum', 20: 'peak' }[new Uint8Array(data)[0]]
      if (accepted && kind && ++counts[kind] === 1) console.log('First sample', kind)
      return
    }
    let message
    try { message = JSON.parse(data) } catch { socket.close(); return }
    if (message?.type === 'server/hello') {
      accepted = Array.isArray(message.payload?.active_roles) && message.payload.active_roles.includes(role)
      console.log('Visualizer negotiated:', accepted)
      if (!accepted) {
        process.exitCode = 1
        return socket.close()
      }
      if (continuous) clearTimeout(timeout)
      delay = 1000
      send('client/state', { visualizer: request })
    }
    if (['stream/start', 'stream/end', 'stream/clear'].includes(message?.type)) {
      console.log(message.type, { ...counts })
    }
  }
  socket.onerror = () => console.error('Sendspin connection failed')
  socket.onclose = ({ code }) => {
    clearTimeout(timeout)
    console.log('Closed', code, counts)
    if (continuous && !process.exitCode && code !== 1008 && code < 4000) {
      console.log('Reconnecting in', delay / 1000, 'seconds')
      setTimeout(connect, delay)
      delay = Math.min(delay * 2, 30000)
    } else if (!accepted) {
      process.exitCode = 1
    }
  }
}

connect()
