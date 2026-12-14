<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

/*
 * Anything of a client site with an expiry date: domain (looked up over
 * RDAP), SSL certificate (read from the ssl monitor), hosting, e-mail hosting
 * and the care plan itself (typed in). Reminders go out once per step of
 * notify_days; notified remembers which steps went out for which date.
 */
return new class extends Migration
{
    public function up(): void
    {
        Schema::create('renewals', function (Blueprint $table) {
            $table->id();
            $table->foreignId('client_site_id')->constrained()->cascadeOnDelete();
            $table->string('kind', 20);
            $table->string('label', 160)->nullable();
            $table->string('provider', 160)->nullable();
            $table->date('expires_on')->nullable();
            $table->string('source', 10)->default('manual');
            $table->string('auto_error', 300)->nullable();
            $table->timestamp('checked_at')->nullable();
            $table->json('flags')->nullable();
            $table->boolean('auto_renews')->default(false);
            $table->json('notify_days');
            $table->json('notified')->nullable();
            $table->timestamp('renewed_at')->nullable();
            $table->text('notes')->nullable();
            $table->timestamps();
            $table->index(['client_site_id', 'kind']);
            $table->index('expires_on');
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('renewals');
    }
};
