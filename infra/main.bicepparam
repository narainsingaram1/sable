using './main.bicep'

param prefix = 'sable'
param imageTag = 'latest'
param deployAks = false
// Secrets: pass on the command line or from CI, never commit them:
//   -p openRouterApiKey=$OPENROUTER_API_KEY
