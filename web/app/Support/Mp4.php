<?php

namespace App\Support;

/**
 * Reads which codecs an MP4 file uses, from its boxes (moov → trak → mdia →
 * hdlr for the track's kind, → minf → stbl → stsd for the codec), without
 * ffmpeg. WhatsApp plays only H.264 video (avc1/avc3) with AAC sound (mp4a).
 */
final class Mp4
{
    /** Boxes read at most, so a broken file cannot keep it busy. */
    private const MAX_BOXES = 2000;

    private int $boxes = 0;

    /** @param  resource  $f */
    private function __construct(private $f, private readonly int $size) {}

    /**
     * @return array{video: list<string>, audio: list<string>}|null each track's
     *                                                              codec (avc1, hvc1, mp4a…) by kind; null when it is not an MP4
     */
    public static function codecs(string $path): ?array
    {
        $size = @filesize($path);
        $f = @fopen($path, 'rb');
        if ($f === false || $size === false || $size < 16) {
            return null;
        }
        try {
            return (new self($f, $size))->read();
        } finally {
            fclose($f);
        }
    }

    private function read(): ?array
    {
        $moov = $this->child(0, $this->size, 'moov');
        if ($moov === null) {
            return null;
        }
        $out = ['video' => [], 'audio' => []];
        foreach ($this->children($moov[0], $moov[1]) as [$type, $start, $end]) {
            if ($type !== 'trak') {
                continue;
            }
            $mdia = $this->child($start, $end, 'mdia');
            $hdlr = $mdia !== null ? $this->child($mdia[0], $mdia[1], 'hdlr') : null;
            // hdlr: version and flags (4), pre_defined (4), then the handler type.
            $handler = $hdlr !== null ? $this->bytes($hdlr[0] + 8, 4) : null;
            $kind = match ($handler) {
                'vide' => 'video',
                'soun' => 'audio',
                default => null,
            };
            if ($kind === null) {
                continue;
            }
            $minf = $this->child($mdia[0], $mdia[1], 'minf');
            $stbl = $minf !== null ? $this->child($minf[0], $minf[1], 'stbl') : null;
            $stsd = $stbl !== null ? $this->child($stbl[0], $stbl[1], 'stsd') : null;
            // stsd: version and flags (4), entry count (4), then the first entry's size (4) and codec (4).
            $codec = $stsd !== null ? $this->bytes($stsd[0] + 12, 4) : null;
            $out[$kind][] = $codec !== null && preg_match('/^[\x20-\x7e]{4}$/', $codec) ? $codec : 'unknown';
        }

        return $out;
    }

    /** @return array{0: int, 1: int}|null the body's start and end of the first child box of this type */
    private function child(int $start, int $end, string $type): ?array
    {
        foreach ($this->children($start, $end) as [$t, $s, $e]) {
            if ($t === $type) {
                return [$s, $e];
            }
        }

        return null;
    }

    /** @return \Generator<array{0: string, 1: int, 2: int}> type, body start and end of each box in the range */
    private function children(int $start, int $end): \Generator
    {
        $at = $start;
        while ($at + 8 <= $end && $this->boxes++ < self::MAX_BOXES) {
            $head = $this->bytes($at, 8);
            if ($head === null) {
                return;
            }
            $size = unpack('N', substr($head, 0, 4))[1];
            $type = substr($head, 4, 4);
            $body = $at + 8;
            if ($size === 1) {
                $large = $this->bytes($at + 8, 8);
                if ($large === null) {
                    return;
                }
                $size = unpack('J', $large)[1];
                $body = $at + 16;
            } elseif ($size === 0) {
                $size = $end - $at;
            }
            if ($size < $body - $at || $at + $size > $end) {
                return;
            }
            yield [$type, $body, $at + $size];
            $at += $size;
        }
    }

    private function bytes(int $at, int $length): ?string
    {
        if ($at < 0 || $at + $length > $this->size || fseek($this->f, $at) !== 0) {
            return null;
        }
        $data = fread($this->f, $length);

        return is_string($data) && strlen($data) === $length ? $data : null;
    }
}
