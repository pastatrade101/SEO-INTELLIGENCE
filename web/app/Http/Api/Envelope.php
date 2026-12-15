<?php

namespace App\Http\Api;

use Illuminate\Auth\AuthenticationException;
use Illuminate\Database\Eloquent\ModelNotFoundException;
use Illuminate\Http\Exceptions\ThrottleRequestsException;
use Illuminate\Http\JsonResponse;
use Illuminate\Validation\ValidationException;
use Symfony\Component\HttpKernel\Exception\HttpExceptionInterface;
use Throwable;

/**
 * The phone app's answer shape (Makutano Sites contract): { success, message,
 * data } on success, { success: false, message, errors: [{ code, field?,
 * message? }] } on failure. Never private.
 */
final class Envelope
{
    public static function ok(mixed $data = null, string $message = 'OK', int $status = 200): JsonResponse
    {
        return self::json(['success' => true, 'message' => $message, 'data' => $data ?? (object) []], $status);
    }

    public static function error(int $status, string $code, string $message, ?string $field = null): JsonResponse
    {
        $error = ['code' => $code, 'message' => $message];
        if ($field !== null) {
            $error['field'] = $field;
        }

        return self::json(['success' => false, 'message' => $message, 'errors' => [$error]], $status);
    }

    /** Any exception on an /api route, in the envelope, without internals. */
    public static function fromException(Throwable $e): JsonResponse
    {
        if ($e instanceof ValidationException) {
            $errors = [];
            foreach ($e->errors() as $field => $messages) {
                $errors[] = ['code' => 'invalid', 'field' => $field, 'message' => $messages[0] ?? 'Not valid.'];
            }

            return self::json(['success' => false, 'message' => $errors[0]['message'] ?? 'Check what was sent.', 'errors' => $errors], 422);
        }
        if ($e instanceof AuthenticationException) {
            return self::error(401, 'unauthenticated', 'Sign in again.');
        }
        if ($e instanceof ModelNotFoundException) {
            return self::error(404, 'not_found', 'Not found.');
        }
        if ($e instanceof ThrottleRequestsException) {
            return self::error(429, 'rate_limited', 'Too many tries. Wait a minute and try again.');
        }
        if ($e instanceof HttpExceptionInterface) {
            $status = $e->getStatusCode();
            $code = [401 => 'unauthenticated', 403 => 'forbidden', 404 => 'not_found', 405 => 'not_found', 409 => 'conflict', 429 => 'rate_limited'][$status] ?? 'error';
            $message = $e->getMessage() !== '' ? $e->getMessage() : ([404 => 'Not found.', 405 => 'Not found.', 403 => 'Not allowed.'][$status] ?? 'That did not work.');

            return self::error($status === 405 ? 404 : $status, $code, $message);
        }

        report($e);

        return self::error(500, 'server_error', 'Something went wrong on the site. Try again in a minute.');
    }

    private static function json(array $body, int $status): JsonResponse
    {
        return response()->json($body, $status, ['Cache-Control' => 'private, no-store'], JSON_UNESCAPED_SLASHES | JSON_UNESCAPED_UNICODE);
    }
}
