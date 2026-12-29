{{- define "corbusier.name" -}}
{{- default .Chart.Name .Values.nameOverride | lower | trunc 63 | trimSuffix "-" -}}
{{- end -}}

{{- define "corbusier.fullname" -}}
{{- if .Values.fullnameOverride -}}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- $name := include "corbusier.name" . -}}
{{- if eq .Release.Name $name -}}
{{- $name | trunc 63 | trimSuffix "-" -}}
{{- else -}}
{{- printf "%s-%s" .Release.Name $name | trunc 63 | trimSuffix "-" -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{- define "corbusier.labels" -}}
app.kubernetes.io/name: {{ include "corbusier.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" }}
{{- end -}}

{{- define "corbusier.selectorLabels" -}}
app.kubernetes.io/name: {{ include "corbusier.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end -}}

{{- define "corbusier.serviceAccountName" -}}
{{- if .Values.serviceAccount.create -}}
{{- default (include "corbusier.fullname" .) .Values.serviceAccount.name -}}
{{- else -}}
{{- default "default" .Values.serviceAccount.name -}}
{{- end -}}
{{- end -}}

{{/*
Validate that secretEnvFromKeys references an existing Secret when set.
*/}}
{{- define "corbusier.validateSecrets" -}}
{{- $raw := .Values.secretEnvFromKeys -}}
{{- if and $raw (not (kindIs "map" $raw)) -}}
{{- fail (printf "secretEnvFromKeys must be a map, got %s" (typeOf $raw)) -}}
{{- end -}}
{{- $sec := $raw | default dict -}}
{{- $esEnabled := .Values.externalSecret.enabled | default false -}}
{{- $esTarget := .Values.externalSecret.targetName -}}
{{- $name := .Values.existingSecretName | default (ternary (default (include "corbusier.fullname" .) $esTarget) "" $esEnabled) -}}
{{- $allowMissing := .Values.allowMissingSecret | default true -}}
{{- $validateExistingSecret := .Values.validateExistingSecret | default false -}}
{{- if and (gt (len $sec) 0) (not $allowMissing) (not $name) -}}
{{- fail "existingSecretName (or externalSecret.targetName / externalSecret.enabled) is required when secretEnvFromKeys is set" -}}
{{- end -}}
{{- if gt (len $sec) 0 -}}
{{- range $k, $secretKey := $sec -}}
{{- if not (regexMatch "^[A-Za-z_][A-Za-z0-9_]*$" $k) -}}
{{- fail (printf "secretEnvFromKeys has invalid env var name %q (must match ^[A-Za-z_][A-Za-z0-9_]*$)" $k) -}}
{{- end -}}
{{- if not $secretKey -}}
{{- fail (printf "secretEnvFromKeys maps %q to an empty secret key" $k) -}}
{{- end -}}
{{- end -}}
{{- if and $validateExistingSecret $name -}}
{{- if not (semverCompare ">=3.2.0" .Capabilities.HelmVersion.Version) -}}
{{- fail "corbusier.validateSecrets requires Helm >= 3.2.0" -}}
{{- end -}}
  {{- $found := lookup "v1" "Secret" .Release.Namespace $name -}}
  {{- $missingSecret := or (not $found) (and (kindIs "slice" $found) (eq (len $found) 0)) -}}
  {{- if and $missingSecret (not $allowMissing) -}}
  {{- fail (printf "Secret %q not found in namespace %q" $name .Release.Namespace) -}}
  {{- end -}}
  {{- if not $missingSecret -}}
{{- $data := (get $found "data") | default dict -}}
{{- $stringData := (get $found "stringData") | default dict -}}
{{- $missing := list -}}
{{- range $k, $secretKey := $sec -}}
{{- if not (or (hasKey $data $secretKey) (hasKey $stringData $secretKey)) -}}
{{- $missing = append $missing $secretKey -}}
{{- end -}}
{{- end -}}
{{- if gt (len $missing) 0 -}}
{{- fail (printf "Secret %q missing keys: %s" $name (join ", " $missing)) -}}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}
{{- end -}}

{{/* Draft 7 cannot compare numeric overrides with another value. */}}
{{- define "corbusier.validateListener" -}}
{{- $port := toString .Values.container.port -}}
{{- $targets := list .Values.service.targetPort -}}
{{- range $probe := list .Values.container.readinessProbe .Values.container.livenessProbe .Values.container.startupProbe -}}
  {{- with $probe -}}
    {{- range $action := list .httpGet .tcpSocket -}}
      {{- with $action -}}
        {{- $targets = append $targets .port -}}
      {{- end -}}
    {{- end -}}
  {{- end -}}
{{- end -}}
{{- range $target := $targets -}}
  {{- if not (has (toString $target) (list "http" $port)) -}}
    {{- fail "service.targetPort and network probe ports must be http or match container.port" -}}
  {{- end -}}
{{- end -}}
{{- end -}}
