<?php

namespace App\Mailbox\Provider;

use RuntimeException;
use Webklex\PHPIMAP\Config;
use Webklex\PHPIMAP\Connection\Protocols\ImapProtocol;
use Webklex\PHPIMAP\Exceptions\ConnectionFailedException;

/**
 * The IMAP protocol from webklex/php-imap, with its own socket: it connects
 * to the address Hosts checked, verifies the certificate against the
 * server's name, and allows TLS 1.2 and 1.3 only. Debug output stays off, so
 * no command (the LOGIN line included) is ever printed.
 */
final class ImapWire extends ImapProtocol
{
    private string $peerName = '';

    /** IDLE: the tag of the IDLE command waiting for DONE, and bytes read but not yet split into lines. */
    private ?string $idleTag = null;

    private string $pending = '';

    public static function make(string $peerName, string $security, int $timeout): self
    {
        $wire = new self(Config::make([]), true, $security === 'ssl' || $security === 'starttls' ? $security : false);
        $wire->peerName = $peerName;
        $wire->setConnectionTimeout($timeout);

        return $wire;
    }

    /** Tests: a wire over a stream whose other end plays the server. */
    public static function overStream($stream): self
    {
        $wire = new self(Config::make([]), false, false);
        $wire->stream = $stream;

        return $wire;
    }

    public function createStream($transport, string $host, int $port, int $timeout)
    {
        $context = stream_context_create(['ssl' => [
            'peer_name' => $this->peerName,
            'verify_peer' => true,
            'verify_peer_name' => true,
            'allow_self_signed' => false,
            'SNI_enabled' => true,
            'crypto_method' => $this->getCryptoMethod(),
        ]]);
        $target = str_contains($host, ':') ? "[{$host}]" : $host;
        $errno = 0;
        $errstr = '';
        $stream = @stream_socket_client("{$transport}://{$target}:{$port}", $errno, $errstr, $timeout, STREAM_CLIENT_CONNECT, $context);
        if (! $stream) {
            $tls = error_get_last()['message'] ?? '';
            throw new ConnectionFailedException(trim($errstr.' '.$tls), $errno);
        }
        stream_set_timeout($stream, $timeout);

        return $stream;
    }

    public function getCryptoMethod(): int
    {
        return STREAM_CRYPTO_METHOD_TLSv1_2_CLIENT | STREAM_CRYPTO_METHOD_TLSv1_3_CLIENT;
    }

    /** The socket, for stream_select while idling. */
    public function socket()
    {
        return $this->stream;
    }

    /**
     * Starts IDLE (RFC 2177): from now on the server tells of changes as they
     * happen. Returns the untagged lines that came before its "+ idling".
     *
     * @return list<string>
     */
    public function idleStart(): array
    {
        $tag = null;
        $this->sendRequest('IDLE', [], $tag);
        $this->idleTag = $tag;
        $seen = [];
        while (true) {
            $line = $this->idleLine();
            if (str_starts_with($line, '+')) {
                return $seen;
            }
            if (str_starts_with($line, $tag.' ')) {
                $this->idleTag = null;
                throw new RuntimeException('the server refused IDLE');
            }
            $seen[] = $line;
        }
    }

    /**
     * Ends IDLE with DONE and waits for the server's OK. Returns the untagged
     * lines that came meanwhile, so no change is lost.
     *
     * @return list<string>
     */
    public function idleDone(): array
    {
        $tag = $this->idleTag;
        if ($tag === null) {
            return [];
        }
        $this->idleTag = null;
        if (@fwrite($this->stream, "DONE\r\n") === false) {
            throw new RuntimeException('connection closed');
        }
        $seen = [];
        while (true) {
            $line = $this->idleLine();
            if (str_starts_with($line, $tag.' ')) {
                if (! preg_match('/^\S+ OK\b/i', $line)) {
                    throw new RuntimeException('the server refused DONE');
                }

                return $seen;
            }
            $seen[] = $line;
        }
    }

    /**
     * The complete lines that have already arrived, without waiting: call it
     * when stream_select says the socket is readable.
     *
     * @return list<string>
     *
     * @throws RuntimeException when the server closed the connection
     */
    public function available(): array
    {
        $got = '';
        stream_set_blocking($this->stream, false);
        try {
            while (($chunk = @fread($this->stream, 8192)) !== false && $chunk !== '') {
                $got .= $chunk;
                if (strlen($this->pending) + strlen($got) > 1_000_000) {
                    throw new RuntimeException('the server sent too much while idling');
                }
            }
            $closed = $chunk === false || ($got === '' && feof($this->stream));
        } finally {
            if (is_resource($this->stream)) {
                stream_set_blocking($this->stream, true);
            }
        }
        $this->pending .= $got;
        $lines = [];
        while (($at = strpos($this->pending, "\n")) !== false) {
            $lines[] = rtrim(substr($this->pending, 0, $at), "\r");
            $this->pending = (string) substr($this->pending, $at + 1);
        }
        if ($closed && $lines === []) {
            throw new RuntimeException('connection closed');
        }

        return $lines;
    }

    /** One line, waiting up to the connection timeout; reads what available() kept first. */
    private function idleLine(): string
    {
        while (($at = strpos($this->pending, "\n")) === false) {
            $chunk = @fgets($this->stream, 65536);
            if ($chunk === false || $chunk === '') {
                $meta = stream_get_meta_data($this->stream);
                throw new RuntimeException(($meta['timed_out'] ?? false) ? 'the server did not answer in time' : 'connection closed');
            }
            $this->pending .= $chunk;
        }
        $line = rtrim(substr($this->pending, 0, $at), "\r");
        $this->pending = (string) substr($this->pending, $at + 1);

        return $line;
    }

    /** UID STORE/MOVE/COPY/EXPUNGE on a set of UIDs, which the library only offers for ranges. */
    public function uidCommand(string $command, array $tokens): void
    {
        $this->requestAndResponse('UID '.$command, $tokens, true);
    }
}
