<?php

use Illuminate\Database\Migrations\Migration;
use Illuminate\Database\Schema\Blueprint;
use Illuminate\Support\Facades\Schema;

return new class extends Migration
{
    public function up(): void
    {
        // Quote requests sent from a results page. Each one is kept here even
        // when the e-mail could not be sent, so no inquiry is lost.
        Schema::create('quote_requests', function (Blueprint $table) {
            $table->id();
            $table->foreignUlid('scan_id')->nullable()->constrained()->nullOnDelete();
            $table->string('host');
            $table->string('name');
            $table->string('email');
            $table->string('phone')->nullable();
            $table->text('message')->nullable();
            // The issues the person asked about: [{rule_id, title, affected}]
            $table->json('issues');
            // sent, failed or not_configured
            $table->string('delivery')->default('not_configured');
            $table->text('delivery_error')->nullable();
            $table->timestamps();
        });
    }

    public function down(): void
    {
        Schema::dropIfExists('quote_requests');
    }
};
