<?php

namespace App\Services;

use RuntimeException;

/** Supabase Auth is not set up, not reachable, or answered with an error other than wrong details. */
class SupabaseAuthException extends RuntimeException {}
